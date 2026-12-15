package native

import (
	"context"
	"sync"
	"time"
)

type routes struct {
	key         string
	ctx         context.Context
	cancel      context.CancelFunc
	mu          sync.Mutex
	retryDirect time.Time
	relay       *relaySession
}

var current struct {
	sync.Mutex
	routes *routes
}

func ResetConnections() {
	current.Lock()
	defer current.Unlock()
	if current.routes != nil {
		current.routes.cancel()
		current.routes = nil
	}
}

func routesFor(d *device) (*routes, error) {
	key, err := digest(d)
	if err != nil {
		return nil, err
	}
	current.Lock()
	defer current.Unlock()
	if r := current.routes; r != nil {
		if r.key == key && r.ctx.Err() == nil {
			return r, nil
		}
		r.cancel()
	}
	ctx, cancel := context.WithCancel(context.Background())
	current.routes = &routes{key: key, ctx: ctx, cancel: cancel}
	return current.routes, nil
}

func (r *routes) coolingDown(now time.Time) bool {
	r.mu.Lock()
	defer r.mu.Unlock()
	return now.Before(r.retryDirect)
}

func (r *routes) directResult(retry time.Time) {
	r.mu.Lock()
	defer r.mu.Unlock()
	r.retryDirect = retry
}

type relaySession struct {
	ctx     context.Context
	stop    context.CancelFunc
	ready   chan struct{}
	link    *secureLink
	mu      sync.Mutex
	pending map[string]chan string
	idle    *time.Timer
}

func (r *routes) session(d *device) *relaySession {
	r.mu.Lock()
	defer r.mu.Unlock()
	if s := r.relay; s != nil && s.ctx.Err() == nil {
		return s
	}
	ctx, stop := context.WithCancel(r.ctx)
	s := &relaySession{ctx: ctx, stop: stop, ready: make(chan struct{}), pending: make(map[string]chan string)}
	r.relay = s
	go s.connect(d)
	return s
}

func (s *relaySession) connect(d *device) {
	timer := time.AfterFunc(12*time.Second, s.stop)
	link, err := openLink(s.ctx, d.Relay.URL, d)
	timer.Stop()
	if err != nil {
		s.stop()
		return
	}
	s.link = link
	s.idle = time.AfterFunc(30*time.Second, s.stop)
	close(s.ready)
	go s.receive()
}

func (s *relaySession) receive() {
	defer s.link.closeSocket()
	defer s.stop()
	defer s.idle.Stop()
	for {
		var result struct {
			ID   string `json:"id"`
			Data string `json:"data"`
		}
		if readFrame(s.link.Conn, &result) != nil {
			return
		}
		s.mu.Lock()
		answer := s.pending[result.ID]
		delete(s.pending, result.ID)
		s.mu.Unlock()
		if answer == nil {
			return
		}
		answer <- result.Data
	}
}

func (s *relaySession) exchange(ctx context.Context, parcel object) (string, error) {
	select {
	case <-s.ready:
	case <-s.ctx.Done():
		return "", invalid
	case <-ctx.Done():
		return "", ctx.Err()
	}
	id := nonce()
	answer := make(chan string, 1)
	s.mu.Lock()
	if len(s.pending) >= 16 || s.ctx.Err() != nil || ctx.Err() != nil {
		s.mu.Unlock()
		return "", invalid
	}
	if !s.idle.Reset(30 * time.Second) {
		s.idle.Stop()
		s.stop()
		s.mu.Unlock()
		return "", invalid
	}
	s.pending[id] = answer
	s.mu.Unlock()
	abort := context.AfterFunc(ctx, s.stop)
	defer abort()
	if err := writeFrame(s.link.Conn, object{"id": id, "packet": parcel}); err != nil {
		s.stop()
		return "", err
	}
	select {
	case data := <-answer:
		if data == "" {
			return "", unavailable
		}
		return data, nil
	case <-s.ctx.Done():
		return "", invalid
	case <-ctx.Done():
		s.stop()
		return "", ctx.Err()
	}
}
