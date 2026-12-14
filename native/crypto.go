package native

import (
	"bytes"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/hkdf"
	"crypto/mldsa"
	"crypto/rand"
	"crypto/sha256"
	"crypto/sha512"
	"crypto/x509"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"math/big"
	"strings"

	jose "github.com/go-jose/go-jose/v4"
	"github.com/gowebpki/jcs"
)

type object = map[string]any
type list = []any

var invalid = errors.New("verification failed")
var enc = base64.RawURLEncoding.Strict()

func bytesOf(value string) []byte {
	data, err := enc.DecodeString(value)
	if err != nil || enc.EncodeToString(data) != value {
		return nil
	}
	return data
}

func random(n int) []byte {
	raw := make([]byte, n)
	rand.Read(raw)
	return raw
}

func nonce() string {
	b := random(16)
	b[6] = b[6]&15 | 64
	b[8] = b[8]&63 | 128
	return fmt.Sprintf("%x-%x-%x-%x-%x", b[:4], b[4:6], b[6:8], b[8:10], b[10:])
}

func canonical(v any) ([]byte, error) {
	data, err := json.Marshal(v)
	if err != nil {
		return nil, err
	}
	return jcs.Transform(data)
}

func digest(v any) (string, error) {
	b, err := canonical(v)
	if err != nil {
		return "", err
	}
	hash := sha512.Sum384(b)
	return enc.EncodeToString(hash[:]), nil
}

func fingerprint(v any) string {
	b, err := canonical(v)
	if err != nil {
		return ""
	}
	hash := sha256.Sum256(b)
	groups := make([]string, 8)
	for i := range groups {
		groups[i] = hex.EncodeToString(hash[2*i : 2*i+2])
	}
	return strings.ToUpper(strings.Join(groups, "-"))
}

func sign(material string, data []byte) (string, error) {
	raw := bytesOf(material)
	defer clear(raw)
	key, err := ecdsa.ParseRawPrivateKey(elliptic.P384(), raw)
	if err != nil {
		return "", err
	}
	hash := sha512.Sum384(data)
	r, s, err := ecdsa.Sign(rand.Reader, key, hash[:])
	if err != nil {
		return "", err
	}
	sig := make([]byte, 96)
	r.FillBytes(sig[:48])
	s.FillBytes(sig[48:])
	return enc.EncodeToString(sig), nil
}

func validEC(material string, data []byte, signature string) bool {
	key, err := x509.ParsePKIXPublicKey(bytesOf(material))
	ec, ok := key.(*ecdsa.PublicKey)
	sig := bytesOf(signature)
	if err != nil || !ok || ec.Curve != elliptic.P384() || len(sig) != 96 {
		return false
	}
	hash := sha512.Sum384(data)
	return ecdsa.Verify(ec, hash[:], new(big.Int).SetBytes(sig[:48]), new(big.Int).SetBytes(sig[48:]))
}

type pair struct {
	EC string `json:"ec"`
	PQ string `json:"pq"`
}

func (keys pair) verify(data []byte, signatures pair) bool {
	key, err := x509.ParsePKIXPublicKey(bytesOf(keys.PQ))
	pq, ok := key.(*mldsa.PublicKey)
	return err == nil && ok && pq.Parameters() == mldsa.MLDSA65() && validEC(keys.EC, data, signatures.EC) &&
		mldsa.Verify(pq, data, bytesOf(signatures.PQ), nil) == nil
}

const channelVersion = "melody-v1"

func derived(root string, salt []byte, channel string) ([]byte, error) {
	secret := bytesOf(root)
	defer clear(secret)
	if len(secret) != 32 || len(salt) != 32 {
		return nil, invalid
	}
	return hkdf.Key(sha512.New384, secret, salt, channelVersion+"/"+channel, 32)
}

func encrypt(recipient jose.Recipient, typ jose.ContentType, payload any) (string, error) {
	cipher, err := jose.NewEncrypter(jose.A256GCM, recipient, new(jose.EncrypterOptions).WithType(typ))
	if err != nil {
		return "", err
	}
	body, err := json.Marshal(payload)
	if err != nil {
		return "", err
	}
	defer clear(body)
	box, err := cipher.Encrypt(body)
	if err != nil {
		return "", err
	}
	return box.CompactSerialize()
}

func seal(root, channel string, value any) (string, error) {
	salt := random(32)
	key, err := derived(root, salt, channel)
	if err != nil {
		return "", err
	}
	defer clear(key)
	return encrypt(jose.Recipient{Algorithm: jose.DIRECT, Key: key, KeyID: enc.EncodeToString(salt)}, channelVersion, value)
}

func open(root, channel, raw string, out any) error {
	parts := strings.SplitN(raw, ".", 6)
	if len(parts) != 5 || parts[1] != "" || len(parts[0]) > 512 || len(bytesOf(parts[2])) != 12 || len(bytesOf(parts[4])) != 16 {
		return invalid
	}
	var header map[string]string
	if json.Unmarshal(bytesOf(parts[0]), &header) != nil || len(header) != 4 || header["typ"] != channelVersion || header["alg"] != "dir" || header["enc"] != "A256GCM" {
		return invalid
	}
	key, err := derived(root, bytesOf(header["kid"]), channel)
	if err != nil {
		return err
	}
	defer clear(key)
	box, err := jose.ParseEncryptedCompact(raw, []jose.KeyAlgorithm{jose.DIRECT}, []jose.ContentEncryption{jose.A256GCM})
	if err != nil {
		return err
	}
	data, err := box.Decrypt(key)
	if err != nil {
		return err
	}
	defer clear(data)
	return decode(data, out)
}

func decode(data []byte, out any) error {
	if !json.Valid(data) {
		return invalid
	}
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	decoder.UseNumber()
	return decoder.Decode(out)
}
