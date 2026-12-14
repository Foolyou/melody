package main

import (
	"bytes"
	"crypto/tls"
	"crypto/x509"
	"encoding/binary"
	"errors"
	"io"
	"net"
	"syscall/js"
	"time"
)

const block = 4096
const limit = 32 << 20

type socket struct {
	input chan []byte
	rest  []byte
}

func (s *socket) Read(p []byte) (int, error) {
	if len(s.rest) == 0 {
		s.rest = <-s.input
	}
	n := copy(p, s.rest)
	s.rest = s.rest[n:]
	return n, nil
}

func (s *socket) Write(p []byte) (int, error) {
	for data := p; len(data) > 0; {
		n := min(len(data), 128<<10)
		dest := js.Global().Get("Uint8Array").New(n)
		js.CopyBytesToJS(dest, data[:n])
		js.Global().Call("emitCiphertext", dest)
		data = data[n:]
	}
	return len(p), nil
}
func (s *socket) Close() error                     { return nil }
func (s *socket) LocalAddr() net.Addr              { return &net.TCPAddr{} }
func (s *socket) RemoteAddr() net.Addr             { return &net.TCPAddr{} }
func (s *socket) SetDeadline(time.Time) error      { return nil }
func (s *socket) SetReadDeadline(time.Time) error  { return nil }
func (s *socket) SetWriteDeadline(time.Time) error { return nil }

func fail() {
	js.Global().Call("rejectTunnel")
}

func forward(c *tls.Conn, frames chan string) {
	for text := range frames {
		length := ((len(text) + 4 + block - 1) / block) * block
		if length > limit {
			fail()
			return
		}
		data := bytes.Repeat([]byte{' '}, length)
		binary.BigEndian.PutUint32(data, uint32(length-4))
		copy(data[4:], text)
		if _, err := c.Write(data); err != nil {
			fail()
			return
		}
		clear(data)
	}
}

func serve(conn *socket, frames chan string, cert []byte) {
	defer fail()
	pinned, err := x509.ParseCertificate(cert)
	if err != nil {
		return
	}
	roots := x509.NewCertPool()
	roots.AddCert(pinned)
	c := tls.Client(conn, &tls.Config{
		RootCAs: roots, ServerName: "tunnel.melody.invalid", MinVersion: tls.VersionTLS13, MaxVersion: tls.VersionTLS13,
		SessionTicketsDisabled: true, CurvePreferences: []tls.CurveID{tls.X25519MLKEM768},
		VerifyConnection: func(s tls.ConnectionState) error {
			if s.DidResume || s.CurveID != tls.X25519MLKEM768 || len(s.PeerCertificates) == 0 || !bytes.Equal(s.PeerCertificates[0].Raw, cert) {
				return errors.New("unexpected coordinator")
			}
			return nil
		},
	})
	if c.Handshake() != nil {
		return
	}
	js.Global().Call("authenticated", c.ConnectionState().CurveID.String())
	go forward(c, frames)
	var header [4]byte
	for {
		if _, err = io.ReadFull(c, header[:]); err != nil {
			return
		}
		size := binary.BigEndian.Uint32(header[:])
		if size < 1 || size > limit-4 || (size+4)%block != 0 {
			return
		}
		data := make([]byte, int(size))
		if _, err = io.ReadFull(c, data); err != nil {
			return
		}
		js.Global().Call("deliverPlaintext", string(bytes.TrimRight(data, " ")))
		clear(data)
	}
}

func copyBytes(v js.Value) []byte {
	data := make([]byte, v.Get("byteLength").Int())
	js.CopyBytesToGo(data, v)
	return data
}

func main() {
	conn := &socket{input: make(chan []byte, 256)}
	frames := make(chan string, 16)
	js.Global().Set("ingest", js.FuncOf(func(_ js.Value, args []js.Value) any {
		select {
		case conn.input <- copyBytes(args[0]):
		default:
			fail()
		}
		return nil
	}))
	js.Global().Set("transmit", js.FuncOf(func(_ js.Value, args []js.Value) any {
		select {
		case frames <- args[0].String():
		default:
			fail()
		}
		return nil
	}))
	serve(conn, frames, copyBytes(js.Global().Get("trustAnchor")))
}
