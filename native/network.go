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
	"net/http"
	"net/url"
	"strings"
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

func clientFor(u *url.URL, pin string) *http.Client {
	config := hybrid(u.Hostname())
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
		_, err := leaf.Verify(x509.VerifyOptions{DNSName: u.Hostname(), Roots: roots})
		return err
	}
	transport := &http.Transport{TLSClientConfig: config, DisableCompression: true, TLSHandshakeTimeout: 8 * time.Second,
		MaxResponseHeaderBytes: 16384, IdleConnTimeout: 10 * time.Second}
	return &http.Client{Transport: transport, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
}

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
	client := clientFor(u, pin)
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
	res, err := client.Do(req)
	if err != nil {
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

func (d *device) tunnel(ctx context.Context, parcel object) (string, error) {
	if d.Relay == nil {
		return "", invalid
	}
	u, err := endpoint(d.Relay.URL)
	if err != nil {
		return "", invalid
	}
	client := clientFor(u, "")
	defer client.CloseIdleConnections()
	u.Scheme = "wss"
	u.Path = "/v2/link"
	ws, res, err := websocket.Dial(ctx, u.String(), &websocket.DialOptions{HTTPClient: client})
	if err != nil {
		return "", err
	}
	defer ws.CloseNow()
	channel, err := exporter(res.TLS)
	if err != nil {
		return "", invalid
	}
	ws.SetReadLimit(2048)
	hello := nonce()
	if err = wsjson.Write(ctx, ws, object{"version": 2, "role": "link", "random": hello}); err != nil {
		return "", err
	}
	kind, proof, err := ws.Read(ctx)
	var answer struct {
		Nonce     string `json:"nonce"`
		Signature string `json:"signature"`
	}
	if err != nil || kind != websocket.MessageText || decode(proof, &answer) != nil || len(answer.Nonce) != 36 {
		return "", invalid
	}
	raw, err := canonical(list{"melody-relay-v2", "relay", "link", hello, answer.Nonce, channel})
	if err != nil || !validEC(d.Relay.PublicKey, raw, answer.Signature) {
		return "", invalid
	}
	cert, err := x509.ParseCertificate(bytesOf(d.Certificate))
	if err != nil {
		return "", invalid
	}
	if err = wsjson.Write(ctx, ws, object{"ready": true}); err != nil {
		return "", err
	}
	config := hybrid("tunnel.melody.invalid")
	config.RootCAs = x509.NewCertPool()
	config.RootCAs.AddCert(cert)
	stream := websocket.NetConn(ctx, ws, websocket.MessageBinary)
	ws.SetReadLimit(128 << 10)
	inner := tls.Client(stream, config)
	if err = inner.HandshakeContext(ctx); err != nil {
		return "", err
	}
	secure := inner.ConnectionState()
	if _, err = exporter(&secure); err != nil || !secure.PeerCertificates[0].Equal(cert) {
		return "", invalid
	}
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

func readFrame(stream io.Reader, value any) error {
	var header [4]byte
	if _, err := io.ReadFull(stream, header[:]); err != nil {
		return err
	}
	size := binary.BigEndian.Uint32(header[:])
	if size == 0 || size > maxPacket-4 || (size+4)%4096 != 0 {
		return invalid
	}
	data := make([]byte, size)
	if _, err := io.ReadFull(stream, data); err != nil {
		return err
	}
	return decode(data, value)
}
