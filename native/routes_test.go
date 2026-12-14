package native

import (
	"crypto/tls"
	"encoding/json"
	"net"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"
)

func TestRelayEnrollmentAndRouting(t *testing.T) {
	f, boot := start(t)
	var gateway struct{ Server string }
	if json.NewEncoder(f.in).Encode(object{"cmd": "gateway"}) != nil {
		t.Fatal("gateway")
	}
	f.read(&gateway)
	register := boot
	register.Server = gateway.Server
	register.Remote = true
	wrong := register
	wrong.Pin = strings.Repeat("0", 32)
	exchange(t, wrong, 403)
	result := exchange(t, register, 200)
	if !result.Remote || result.Device == nil || result.Device.Server != boot.Server || result.Device.Relay == nil || result.Device.Relay.URL != gateway.Server {
		t.Fatal("unverified addresses")
	}
	exchange(t, register, 403)
	q := input{Device: result.Device, Call: object{"type": "state", "space": "", "session": ""}}
	if exchange(t, q, 200).Remote {
		t.Fatal("direct not preferred")
	}
	q.Mode = "relay"
	if !exchange(t, q, 200).Remote {
		t.Fatal("relay only")
	}
	q.Mode = "auto"
	d := *result.Device
	q.Device = &d
	d.Peer = enc.EncodeToString(random(32))
	exchange(t, q, 503)
	var delivered atomic.Int32
	dropped := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		delivered.Add(1)
		panic(http.ErrAbortHandler)
	}))
	dropped.TLS = &tls.Config{MinVersion: tls.VersionTLS13, CurvePreferences: []tls.CurveID{tls.X25519MLKEM768}}
	dropped.StartTLS()
	defer dropped.Close()
	d.Server = dropped.URL
	d.Peer = certificateHash(dropped.Certificate())
	exchange(t, q, 503)
	if delivered.Load() != 1 {
		t.Fatal("ambiguous delivery was retried")
	}
	d.Peer = result.Device.Peer
	closed, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal("listen")
	}
	d.Server = "https://" + closed.Addr().String()
	closed.Close()
	if !exchange(t, q, 200).Remote {
		t.Fatal("no failover")
	}
	q.Mode = "direct"
	exchange(t, q, 503)
	q.Mode = "auto"
	d.Server = boot.Server
	if exchange(t, q, 200).Remote {
		t.Fatal("direct did not recover")
	}
	d.Peer = ""
	d.Server = ""
	if !exchange(t, q, 200).Remote {
		t.Fatal("no relay without private address")
	}
	q.Mode = "direct"
	exchange(t, q, 503)
	q.Mode = "invalid"
	exchange(t, q, 400)
}

func TestRelayRefusesExchangedCertAndWrongAddress(t *testing.T) {
	f, boot := start(t)
	var gateway struct{ Server string }
	json.NewEncoder(f.in).Encode(object{"cmd": "gateway"})
	f.read(&gateway)
	wrong := boot
	wrong.Server = gateway.Server
	wrong.Remote = true
	f.request("impostor", "")
	exchange(t, wrong, 503)
	f.request("restore", "")
	d := exchange(t, wrong, 200).Device
	for _, s := range []string{"https://public.example.invalid", gateway.Server, "http://localhost", "https://name@localhost"} {
		hint := directHint{URL: s, Certificate: d.Certificate}
		if hint.apply(d) == nil {
			t.Fatal("accepted foreign direct hint")
		}
	}
}
