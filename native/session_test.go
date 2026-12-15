package native

import (
	"context"
	"testing"
	"time"
)

func TestRelaySessionRecovery(t *testing.T) {
	f, boot := start(t)
	d := exchange(t, boot, 200).Device
	state := input{Device: d, Mode: "relay", Call: object{"type": "state", "space": "", "session": ""}}
	first := exchange(t, state, 200)
	r, err := routesFor(d)
	if err != nil || !first.Remote {
		t.Fatal("relay unavailable")
	}
	s := r.session(d)
	watch := input{Device: d, Mode: "relay", Call: object{"type": "watch", "space": record(first.Value["space"])["id"], "revision": first.Value["revision"]}}
	done := make(chan output, 1)
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	go func() { done <- watch.run(ctx) }()
	deadline := time.Now().Add(3 * time.Second)
	for {
		s.mu.Lock()
		pending := len(s.pending)
		s.mu.Unlock()
		if pending == 1 {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("watch did not start")
		}
		time.Sleep(5 * time.Millisecond)
	}
	for range 3 {
		if !exchange(t, state, 200).Remote || r.session(d) != s {
			t.Fatal("fresh handshake for concurrent state")
		}
	}
	select {
	case <-done:
		t.Fatal("state blocked behind watch")
	default:
	}
	ResetConnections()
	select {
	case result := <-done:
		if result.Code != 503 {
			t.Fatal("old watch survived reset")
		}
	case <-time.After(2 * time.Second):
		t.Fatal("reset left a blocked reader")
	}
	exchange(t, state, 200)
	r, _ = routesFor(d)
	next := r.session(d)
	if next == s || s.ctx.Err() == nil {
		t.Fatal("reused invalidated link")
	}
	f.request("restore", "")
	select {
	case <-next.ctx.Done():
	case <-time.After(3 * time.Second):
		t.Fatal("dropped connection stayed cached")
	}
	exchange(t, state, 200)
	if r.session(d) == next {
		t.Fatal("stale tunnel after restart")
	}

	state.Mode = "auto"
	until := time.Now().Add(10 * time.Second)
	r.directResult(until)
	if r.coolingDown(until) || !exchange(t, state, 200).Remote {
		t.Fatal("direct retry window")
	}
	state.Mode = "direct"
	if exchange(t, state, 200).Remote || r.coolingDown(time.Now()) {
		t.Fatal("explicit direct blocked by previous outage")
	}
	state.Mode = "auto"
	if exchange(t, state, 200).Remote {
		t.Fatal("auto failed to return to direct")
	}
}
