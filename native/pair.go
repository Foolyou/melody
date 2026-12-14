package native

import (
	"bytes"
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"net/netip"
	"strings"
	"time"

	jose "github.com/go-jose/go-jose/v4"
)

type device struct {
	Version     int    `json:"version"`
	ID          string `json:"id"`
	Server      string `json:"server"`
	Pin         string `json:"pin"`
	Peer        string `json:"peer"`
	Signing     string `json:"signing"`
	Seed        string `json:"seed"`
	Token       string `json:"token"`
	Route       string `json:"route"`
	Certificate string `json:"certificate"`
	Relay       *relay `json:"relay,omitempty"`
}

type directHint struct {
	URL         string `json:"url"`
	Certificate string `json:"certificate"`
}

func (hint *directHint) apply(d *device) error {
	if hint == nil {
		return nil
	}
	u, err := endpoint(hint.URL)
	if err != nil || u.String() != hint.URL || d.Relay == nil || u.String() == d.Relay.URL {
		return invalid
	}
	host := u.Hostname()
	ip, err := netip.ParseAddr(host)
	if host != "localhost" && (err != nil || !ip.IsPrivate() && !ip.IsLoopback() && !netip.MustParsePrefix("100.64.0.0/10").Contains(ip)) {
		return invalid
	}
	cert, err := x509.ParseCertificate(bytesOf(hint.Certificate))
	if err != nil {
		return invalid
	}
	roots := x509.NewCertPool()
	roots.AddCert(cert)
	if _, err = cert.Verify(x509.VerifyOptions{DNSName: host, Roots: roots}); err != nil {
		return invalid
	}
	d.Server = u.String()
	d.Peer = certificateHash(cert)
	return nil
}

type challenge struct {
	Coordinator pair            `json:"coordinator"`
	Certificate string          `json:"certificate"`
	Relay       *relay          `json:"relay,omitempty"`
	Nonce       string          `json:"nonce"`
	Purpose     string          `json:"purpose"`
	Expires     int64           `json:"expires"`
	Ephemeral   json.RawMessage `json:"ephemeral"`
	Binding     string          `json:"binding"`
}

type identityProof struct {
	Statement  challenge `json:"statement"`
	Signatures pair      `json:"signatures"`
}

func (proof identityProof) validate(pin, nonce, binding string) (*ecdsa.PublicKey, error) {
	info := proof.Statement
	now := time.Now().UnixMilli()
	if info.Nonce != nonce || info.Purpose != "pair" || info.Expires <= now || info.Expires > now+90000 || binding == "" || info.Binding != binding || fingerprint(info.Coordinator) != pin || pin == "" {
		return nil, invalid
	}
	data, err := canonical(list{"melody-admission-v2", info})
	if err != nil || !info.Coordinator.verify(data, proof.Signatures) {
		return nil, invalid
	}
	cert, err := x509.ParseCertificate(bytesOf(info.Certificate))
	if err != nil || cert.VerifyHostname("tunnel.melody.invalid") != nil {
		return nil, invalid
	}
	if info.Relay != nil {
		if _, err := endpoint(info.Relay.URL); err != nil {
			return nil, invalid
		}
		key, err := x509.ParsePKIXPublicKey(bytesOf(info.Relay.PublicKey))
		pk, ok := key.(*ecdsa.PublicKey)
		if err != nil || !ok || pk.Curve != elliptic.P384() {
			return nil, invalid
		}
	}
	var key jose.JSONWebKey
	if json.Unmarshal(info.Ephemeral, &key) != nil {
		return nil, invalid
	}
	pub, ok := key.Key.(*ecdsa.PublicKey)
	if !ok || pub.Curve != elliptic.P384() || !key.Valid() {
		return nil, invalid
	}
	return pub, nil
}

func enroll(ctx context.Context, in input) output {
	u, err := endpoint(strings.TrimSpace(in.Server))
	if err != nil {
		return problem(400, "请填写 HTTPS 地址和端口，不要包含路径或账户。")
	}
	pin := strings.ToUpper(strings.NewReplacer("-", "", " ", "", "\n", "", "\r", "").Replace(in.Pin))
	if len(pin) != 32 || len(in.Code) != 10 || strings.TrimSpace(in.Name) == "" {
		return problem(400, "请核对设备名、协调端指纹和十位配对码。")
	}
	groups := make([]string, 8)
	for i := range groups {
		groups[i] = pin[i*4 : i*4+4]
	}
	pin = strings.Join(groups, "-")
	n := nonce()
	var proof identityProof
	var link *secureLink
	var state tls.ConnectionState
	hello := object{"purpose": "pair", "nonce": n}
	if in.Remote {
		link, err = openLink(ctx, u.String(), nil)
		if err != nil {
			return problem(503, "无法建立中继通道。请核对中继地址和服务状态。配对码未发送。")
		}
		defer link.closeSocket()
		state = link.ConnectionState()
		err = link.join("identity", hello, &proof)
	} else {
		var direct *tls.ConnectionState
		direct, err = post(ctx, u.String(), "/v3/identity", "", "", hello, &proof)
		if err == nil && direct != nil {
			state = *direct
		}
	}
	if err == httpStatus(429) {
		return problem(429, "配对尝试过多，请稍后重试。配对码未发送。")
	}
	if err != nil {
		return problem(503, "无法取得协调端证明。请核对配对方式、地址及证书。配对码未发送。")
	}
	binding, err := exporter(&state)
	key, verifyErr := proof.validate(pin, n, binding)
	if err != nil || verifyErr != nil || (link != nil && (!link.verify(proof.Statement.Relay) || !bytes.Equal(bytesOf(proof.Statement.Certificate), state.PeerCertificates[0].Raw))) {
		return problem(403, "协调端或中继身份、签名、连接不匹配。配对码未发送，请从可信终端核对。")
	}
	peer := certificateHash(state.PeerCertificates[0])
	signing, err := ecdsa.GenerateKey(elliptic.P384(), rand.Reader)
	if err != nil {
		return internalError
	}
	pub, err := x509.MarshalPKIXPublicKey(signing.Public())
	if err != nil {
		return internalError
	}
	private, err := signing.Bytes()
	if err != nil {
		return internalError
	}
	defer clear(private)
	reply := enc.EncodeToString(random(32))
	box, err := encrypt(jose.Recipient{Algorithm: jose.ECDH_ES, Key: key}, "melody-admission-v2", object{
		"purpose": "pair", "nonce": n, "reply": reply,
		"body": object{"name": strings.TrimSpace(in.Name), "code": in.Code, "publicKey": enc.EncodeToString(pub)}})
	if err != nil || time.Now().UnixMilli() >= proof.Statement.Expires {
		return internalError
	}
	var response packet
	payload := object{"nonce": n, "data": box}
	if link != nil {
		err = link.join("pair", payload, &response)
	} else {
		_, err = post(ctx, u.String(), "/v3/pair", peer, "", payload, &response)
	}
	if err != nil {
		if err == httpStatus(429) {
			return problem(429, "配对请求过多，请稍后再试。")
		}
		if err == httpStatus(403) {
			return problem(403, "配对码无效、已使用或已过期，请在可信设备重新生成。")
		}
		if err == httpStatus(400) {
			return problem(400, "请改用不含隐私信息的设备别名。")
		}
		return problem(503, "配对未确认。请检查网络，在管理端核对设备并重新生成配对码。")
	}
	var result struct {
		Nonce string `json:"nonce"`
		Body  struct {
			Direct *directHint `json:"direct,omitempty"`
			User   object      `json:"user"`
			Seed   string      `json:"seed"`
			Route  string      `json:"route"`
			Token  string      `json:"token"`
		} `json:"body"`
	}
	if open(reply, "enroll-response", response.Data, &result) != nil || result.Nonce != n {
		return internalError
	}
	b := result.Body
	d := device{Version: 3, ID: field(b.User, "id"), Server: u.String(), Pin: pin, Peer: peer, Signing: enc.EncodeToString(private), Seed: b.Seed, Route: b.Route, Token: b.Token, Certificate: proof.Statement.Certificate, Relay: proof.Statement.Relay}
	if link != nil {
		d.Server = ""
		d.Peer = ""
		if err = b.Direct.apply(&d); err != nil {
			return problem(503, "直连配置与已核验的协调端不匹配，请在管理端核对授权。")
		}
	}
	if !d.valid() {
		return internalError
	}
	return output{Code: 200, Device: &d, Value: b.User, Remote: link != nil}
}

func (d *device) valid() bool {
	return d != nil && d.Version == 3 && d.ID != "" && len(d.Pin) == 39 && (d.Server != "" && len(bytesOf(d.Peer)) == 32 || d.Server == "" && d.Peer == "" && d.Relay != nil) && len(bytesOf(d.Signing)) == 48 && len(bytesOf(d.Seed)) == 32 && len(bytesOf(d.Token)) == 32 && len(bytesOf(d.Route)) == 32
}
