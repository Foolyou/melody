package native

import (
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/x509"
	"encoding/json"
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
	state, err := post(ctx, u.String(), "/v3/identity", "", "", object{"purpose": "pair", "nonce": n}, &proof)
	if err != nil {
		return problem(503, "无法取得协调端证明。请核对地址、局域网权限、证书和服务版本。配对码未发送。")
	}
	binding, err := exporter(state)
	key, verifyErr := proof.validate(pin, n, binding)
	if err != nil || verifyErr != nil {
		return problem(403, "协调端身份、签名或连接不匹配。配对码未发送，请在电脑上核对指纹。")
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
	if _, err = post(ctx, u.String(), "/v3/pair", peer, "", object{"nonce": n, "data": box}, &response); err != nil {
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
			User  object `json:"user"`
			Seed  string `json:"seed"`
			Route string `json:"route"`
			Token string `json:"token"`
		} `json:"body"`
	}
	if open(reply, "enroll-response", response.Data, &result) != nil || result.Nonce != n {
		return internalError
	}
	b := result.Body
	d := device{Version: 3, ID: field(b.User, "id"), Server: u.String(), Pin: pin, Peer: peer, Signing: enc.EncodeToString(private), Seed: b.Seed, Route: b.Route, Token: b.Token, Certificate: proof.Statement.Certificate, Relay: proof.Statement.Relay}
	if !d.valid() {
		return internalError
	}
	return output{Code: 200, Device: &d, Value: b.User}
}

func (d *device) valid() bool {
	return d != nil && d.Version == 3 && d.ID != "" && len(d.Pin) == 39 && len(bytesOf(d.Peer)) == 32 && len(bytesOf(d.Signing)) == 48 && len(bytesOf(d.Seed)) == 32 && len(bytesOf(d.Token)) == 32 && len(bytesOf(d.Route)) == 32
}
