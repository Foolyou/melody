package native

import (
	"bytes"
	"context"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"encoding/binary"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"net/http/httptrace"
	"net/url"
	"strings"
	"sync/atomic"
	"time"

	"github.com/coder/websocket"
	"github.com/coder/websocket/wsjson"
)

const maxPacket = 32 << 20

func endpoint(address string) (*url.URL, error) {
	u, err := url.Parse(address)
	if err != nil || len(address) > 2048 || u.Scheme != "https" || u.Hostname() == "" || u.User != nil || u.RawQuery != "" || u.ForceQuery || u.Fragment != "" || u.RawFragment != "" || u.RawPath != "" || strings.ContainsAny(address, "#%") || u.Path != "" && u.Path != "/" {
		return nil, invalid
	}
	u.Path = ""
	host := strings.ToLower(u.Hostname())
	if strings.Contains(host, ":") {
		host = "[" + host + "]"
	}
	if port := u.Port(); port != "" && port != "443" {
		host += ":" + port
	}
	u.Host = host
	return u, nil
}

func exporter(cs *tls.ConnectionState) (string, error) {
	if cs == nil || !cs.HandshakeComplete || cs.Version != tls.VersionTLS13 || cs.DidResume || cs.CurveID != tls.X25519MLKEM768 {
		return "", invalid
	}
	data, err := cs.ExportKeyingMaterial("EXPORTER-Channel-Binding", []byte{}, 32)
	if err != nil {
		return "", err
	}
	return enc.EncodeToString(data), nil
}

func certificateHash(cert *x509.Certificate) string {
	digest := sha256.Sum256(cert.Raw)
	return enc.EncodeToString(digest[:])
}

func hybrid(name string) *tls.Config {
	return &tls.Config{ServerName: name, MinVersion: tls.VersionTLS13, MaxVersion: tls.VersionTLS13,
		CurvePreferences: []tls.CurveID{tls.X25519MLKEM768}, SessionTicketsDisabled: true}
}

func checkedTLS(name, pin string) *tls.Config {
	config := hybrid(name)
	config.InsecureSkipVerify = true
	config.VerifyConnection = func(cs tls.ConnectionState) error {
		if cs.Version != tls.VersionTLS13 || cs.DidResume || cs.CurveID != tls.X25519MLKEM768 || len(cs.PeerCertificates) == 0 {
			return invalid
		}
		leaf := cs.PeerCertificates[0]
		if pin != "" && certificateHash(leaf) != pin {
			return invalid
		}
		roots := x509.NewCertPool()
		roots.AddCert(leaf)
		_, err := leaf.Verify(x509.VerifyOptions{DNSName: name, Roots: roots})
		return err
	}
	return config
}

func clientFor(u *url.URL, pin string, dialTimeout time.Duration) *http.Client {
	config := checkedTLS(u.Hostname(), pin)
	dialer := net.Dialer{Timeout: dialTimeout}
	transport := &http.Transport{TLSClientConfig: config, DialContext: dialer.DialContext, DisableCompression: true, TLSHandshakeTimeout: 4 * time.Second,
		MaxResponseHeaderBytes: 16384, IdleConnTimeout: 10 * time.Second}
	return &http.Client{Transport: transport, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
}

var noRoute = errors.New("direct route unreachable before send")

type httpStatus int

func (s httpStatus) Error() string { return "request rejected" }

func post(ctx context.Context, server, path, pin, credential string, in, out any) (*tls.ConnectionState, error) {
	if pin == "" && (path != "/v3/identity" || credential != "") {
		return nil, invalid
	}
	u, err := endpoint(server)
	if err != nil {
		return nil, err
	}
	client := clientFor(u, pin, 1500*time.Millisecond)
	defer client.CloseIdleConnections()
	body, err := json.Marshal(in)
	if err != nil {
		return nil, err
	}
	defer clear(body)
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, u.String()+path, bytes.NewReader(body))
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("X-Melody", "1")
	if credential != "" {
		req.Header.Set("X-Melody-Session", credential)
	}
	var connected atomic.Bool
	trace := &httptrace.ClientTrace{GotConn: func(httptrace.GotConnInfo) { connected.Store(true) }}
	req = req.WithContext(httptrace.WithClientTrace(req.Context(), trace))
	res, err := client.Do(req)
	if err != nil {
		var op *net.OpError
		var timed net.Error
		if !connected.Load() && ctx.Err() == nil && (errors.As(err, &op) && op.Op == "dial" || errors.As(err, &timed) && timed.Timeout()) {
			return nil, noRoute
		}
		return nil, err
	}
	defer res.Body.Close()
	if res.StatusCode != 200 {
		return nil, httpStatus(res.StatusCode)
	}
	limit := int64(maxPacket)
	if path != "/v3/packet" {
		limit = 64 << 10
	}
	raw, err := io.ReadAll(io.LimitReader(res.Body, limit+1))
	if err != nil || int64(len(raw)) > limit {
		return nil, invalid
	}
	if err := decode(raw, out); err != nil {
		return nil, err
	}
	return res.TLS, nil
}

type relay struct {
	URL       string `json:"url"`
	PublicKey string `json:"publicKey"`
}

type secureLink struct {
	*tls.Conn
	closeSocket func() error
	origin      string
	proof       []byte
	signature   string
}

func (l *secureLink) verify(r *relay) bool {
	return r != nil && l.origin == r.URL && validEC(r.PublicKey, l.proof, l.signature)
}

func openLink(ctx context.Context, address string, expected *device) (*secureLink, error) {
	u, err := endpoint(address)
	if err != nil {
		return nil, invalid
	}
	link := &secureLink{origin: u.String()}
	client := clientFor(u, "", 8*time.Second)
	defer client.CloseIdleConnections()
	u.Scheme = "wss"
	u.Path = "/v2/link"
	ws, res, err := websocket.Dial(ctx, u.String(), &websocket.DialOptions{HTTPClient: client})
	if err != nil {
		return nil, err
	}
	ok := false
	defer func() {
		if !ok {
			ws.CloseNow()
		}
	}()
	channel, err := exporter(res.TLS)
	if err != nil {
		return nil, invalid
	}
	ws.SetReadLimit(2048)
	hello := nonce()
	if err = wsjson.Write(ctx, ws, object{"version": 2, "role": "link", "random": hello}); err != nil {
		return nil, err
	}
	kind, proof, err := ws.Read(ctx)
	var answer struct {
		Nonce     string `json:"nonce"`
		Signature string `json:"signature"`
	}
	if err != nil || kind != websocket.MessageText || decode(proof, &answer) != nil || len(answer.Nonce) != 36 || len(answer.Signature) != 128 {
		return nil, invalid
	}
	link.proof, err = canonical(list{"melody-relay-v2", "relay", "link", hello, answer.Nonce, channel})
	link.signature = answer.Signature
	if err != nil || expected != nil && !link.verify(expected.Relay) {
		return nil, invalid
	}
	config := checkedTLS("tunnel.melody.invalid", "")
	if expected != nil {
		cert, err := x509.ParseCertificate(bytesOf(expected.Certificate))
		if err != nil {
			return nil, invalid
		}
		config = hybrid("tunnel.melody.invalid")
		config.RootCAs = x509.NewCertPool()
		config.RootCAs.AddCert(cert)
	}
	if err = wsjson.Write(ctx, ws, object{"ready": true}); err != nil {
		return nil, err
	}
	stream := websocket.NetConn(ctx, ws, websocket.MessageBinary)
	ws.SetReadLimit(128 << 10)
	link.Conn = tls.Client(stream, config)
	if err = link.HandshakeContext(ctx); err != nil {
		return nil, err
	}
	secure := link.ConnectionState()
	if _, err = exporter(&secure); err != nil || expected != nil && !bytes.Equal(secure.PeerCertificates[0].Raw, bytesOf(expected.Certificate)) {
		return nil, invalid
	}
	link.closeSocket = ws.CloseNow
	ok = true
	return link, nil
}

func (l *secureLink) join(kind string, body, out any) error {
	if err := writeFrame(l.Conn, object{"join": kind, "body": body}); err != nil {
		return err
	}
	var response struct {
		Status int
		Value  json.RawMessage
	}
	if err := readLimitedFrame(l.Conn, &response, 65536); err != nil {
		return err
	}
	if response.Status != 200 {
		return httpStatus(response.Status)
	}
	return decode(response.Value, out)
}

func (d *device) tunnel(ctx context.Context, parcel object) (string, error) {
	if d.Relay == nil {
		return "", invalid
	}
	link, err := openLink(ctx, d.Relay.URL, d)
	if err != nil {
		return "", err
	}
	defer link.closeSocket()
	inner := link.Conn
	id := nonce()
	if err = writeFrame(inner, object{"id": id, "packet": parcel}); err != nil {
		return "", err
	}
	var result struct {
		ID   string `json:"id"`
		Data string `json:"data"`
	}
	if err = readFrame(inner, &result); err != nil || result.ID != id {
		return "", invalid
	}
	if result.Data == "" {
		return "", unavailable
	}
	return result.Data, nil
}

var unavailable = errors.New("access not confirmed")

func writeFrame(stream io.Writer, value any) error {
	body, err := json.Marshal(value)
	if err != nil {
		return err
	}
	size := (len(body) + 4 + 4095) &^ 4095
	if size > maxPacket {
		return invalid
	}
	data := bytes.Repeat([]byte{' '}, size)
	binary.BigEndian.PutUint32(data, uint32(size-4))
	copy(data[4:], body)
	n, err := stream.Write(data)
	if err == nil && n != size {
		return io.ErrShortWrite
	}
	return err
}

func readFrame(stream io.Reader, value any) error { return readLimitedFrame(stream, value, maxPacket) }
func readLimitedFrame(stream io.Reader, value any, limit uint32) error {
	var header [4]byte
	if _, err := io.ReadFull(stream, header[:]); err != nil {
		return err
	}
	size := binary.BigEndian.Uint32(header[:])
	if size == 0 || size > limit-4 || (size+4)%4096 != 0 {
		return invalid
	}
	data := make([]byte, size)
	if _, err := io.ReadFull(stream, data); err != nil {
		return err
	}
	return decode(data, value)
}
