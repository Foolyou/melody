package native

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"io"
	"os/exec"
	"strings"
	"testing"
	"time"
)

type fixture struct {
	t   *testing.T
	in  io.Writer
	out *bufio.Reader
}

func start(t *testing.T) (fixture, input) {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 90*time.Second)
	t.Cleanup(cancel)
	cmd := exec.CommandContext(ctx, "node", "../dist/tests/mobile.js")
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		t.Fatal("fixture output unavailable")
	}
	stdin, err := cmd.StdinPipe()
	if err != nil {
		t.Fatal("fixture input unavailable")
	}
	if cmd.Start() != nil {
		t.Fatal("build service before integration tests")
	}
	f := fixture{t, stdin, bufio.NewReader(stdout)}
	t.Cleanup(func() {
		json.NewEncoder(stdin).Encode(object{"cmd": "end"})
		stdin.Close()
		if err := cmd.Wait(); err != nil {
			t.Error("fixture shutdown failed")
		}
	})
	var boot input
	f.read(&boot)
	return f, boot
}
func (f fixture) read(out any) {
	f.t.Helper()
	line, err := f.out.ReadBytes('\n')
	if err != nil || decode(line, out) != nil {
		f.t.Fatal("fixture not ready")
	}
}
func (f fixture) request(cmd, run string) (int, int) {
	f.t.Helper()
	if json.NewEncoder(f.in).Encode(object{"cmd": cmd, "run": run}) != nil {
		f.t.Fatal("fixture unavailable")
	}
	var result struct {
		Calls    int
		Controls int
	}
	f.read(&result)
	return result.Calls, result.Controls
}

func exchange(t *testing.T, req input, want int) output {
	t.Helper()
	b, err := json.Marshal(req)
	if err != nil {
		t.Fatal("encode")
	}
	var out output
	if decode(Run(b), &out) != nil {
		t.Fatal("bad output")
	}
	if out.Code != want {
		t.Fatalf("status %d, expected %d: %s", out.Code, want, out.Message)
	}
	return out
}

func TestMobileWorkflow(t *testing.T) {
	f, boot := start(t)
	wrong := boot
	wrong.Pin = strings.Repeat("0", 32)
	exchange(t, wrong, 403)
	owner := exchange(t, boot, 200)
	if owner.Value["owner"] != true {
		t.Fatal("not owner")
	}
	exchange(t, boot, 403)
	d := owner.Device
	remote := false
	call := func(command object, scope object, status int) object {
		t.Helper()
		return exchange(t, input{Call: command, Scope: scope, Device: d, Remote: remote}, status).Value
	}
	state := func(session string) object {
		t.Helper()
		return call(object{"type": "state", "space": "", "session": session}, nil, 200)
	}
	current := state("")
	scope := record(current["space"])
	space := scope["id"]
	node := record(array(scope["machines"])[0])["id"]
	mutate := func(action object, key string, status int) object {
		t.Helper()
		return call(object{"type": "action", "input": object{"space": space, "request": key, "action": action}}, scope, status)
	}
	action := func(a object) object { t.Helper(); return mutate(a, nonce(), 200) }
	wait := func(id, phase string) object {
		t.Helper()
		end := time.Now().Add(6 * time.Second)
		for time.Now().Before(end) {
			latest := state(id)
			scope = record(latest["space"])
			focus := record(latest["focus"])
			if focus["phase"] == phase {
				return focus
			}
			time.Sleep(60 * time.Millisecond)
		}
		t.Fatalf("missing phase %s", phase)
		return nil
	}
	manage := object{"type": "manage", "node": node, "allowModel": true, "allowNative": false, "busy": false, "tags": list{}}
	action(manage)
	remote = true
	scope = record(state("")["space"])
	altered := *d
	bad := *d.Relay
	bad.PublicKey = enc.EncodeToString(random(100))
	altered.Relay = &bad
	read := object{"type": "state", "space": "", "session": ""}
	exchange(t, input{Device: &altered, Call: read, Remote: true}, 503)
	altered = *d
	altered.Certificate = enc.EncodeToString(random(32))
	exchange(t, input{Device: &altered, Call: read, Remote: true}, 503)
	altered = *d
	altered.Peer = enc.EncodeToString(random(32))
	exchange(t, input{Device: &altered, Call: read}, 503)
	invite := action(object{"type": "pair", "target": "client"})
	member := boot
	member.Code = field(invite, "code")
	phone := exchange(t, member, 200)
	pending := exchange(t, input{Device: phone.Device, Call: read, Remote: true}, 202)
	if len(pending.Value) != 1 {
		t.Fatal("pending access")
	}
	action(object{"type": "confirmClient", "client": phone.Device.ID, "fingerprint": pending.Value["fingerprint"]})
	other := action(object{"type": "newSpace", "name": "个人", "strict": true})
	exchange(t, input{Device: phone.Device, Call: object{"type": "state", "space": other["id"], "session": ""}}, 403)
	bot := action(object{"type": "saveBot", "bot": "", "name": "茶园", "project": "garden", "host": node, "nodes": list{node}, "preferred": "", "requires": list{}, "partners": list{}, "persona": "", "memory": "红茶 🍃"})
	action(object{"type": "primary", "bot": bot["id"]})
	created := action(object{"type": "session", "node": node, "project": "garden", "bot": bot["id"], "name": "春季计划", "independent": false})
	session := field(created, "id")
	scope = record(state(session)["space"])
	send := object{"type": "send", "session": session, "text": "检查 🍵 < & >，再给出结论", "node": "", "requires": list{}, "mode": "chat"}
	key := nonce()
	run := field(mutate(send, key, 200), "id")
	wait(session, "running")
	remote = false
	if field(mutate(send, key, 200), "id") != run {
		t.Fatal("idempotency")
	}
	if call(object{"type": "receipt", "request": key, "space": space}, nil, 200)["recorded"] != true {
		t.Fatal("receipt")
	}
	action(object{"type": "steer", "run": run, "text": "先核对数据"})
	time.Sleep(160 * time.Millisecond)
	f.request("input", run)
	requestID := record(wait(session, "input")["ask"])["id"]
	remote = true
	action(object{"type": "answer", "run": run, "requestId": requestID, "accept": true, "answers": object{"scope": "手机"}})
	wait(session, "running")
	f.request("approve", run)
	requestID = record(wait(session, "approval")["ask"])["id"]
	approval := object{"type": "answer", "run": run, "requestId": requestID, "accept": true}
	action(approval)
	wait(session, "running")
	mutate(approval, nonce(), 409)
	calls, controls := f.request("finish", run)
	if calls != 1 || controls != 3 {
		t.Fatalf("expected one execution, three controls; got %d and %d", calls, controls)
	}
	wait(session, "completed")
	action(object{"type": "revokeClient", "client": phone.Device.ID})
	exchange(t, input{Device: phone.Device, Call: read}, 401)
	exchange(t, input{Device: phone.Device, Call: read, Remote: true}, 502)
	remote = false
	f.request("restart", "")
	wait(session, "completed")
	call(object{"type": "logout"}, nil, 200)
	exchange(t, input{Device: d, Call: read}, 401)
}

func TestFrameAndOrigins(t *testing.T) {
	for _, address := range []string{"http://localhost", "https://a@b.invalid", "https://example.invalid/app", "https://example.invalid?x", "https://localhost#"} {
		if _, err := endpoint(address); err == nil {
			t.Fatal("unsafe endpoint")
		}
	}
	var b bytes.Buffer
	if writeFrame(&b, object{"value": true}) != nil || b.Len() != 4096 {
		t.Fatal("padding")
	}
	var obj object
	if readFrame(&b, &obj) != nil || obj["value"] != true {
		t.Fatal("framing")
	}
	for _, bad := range [][]byte{{0, 0, 0, 0}, {0, 0, 0, 4}, {255, 255, 255, 252}, {0, 0, 15, 252}} {
		if readFrame(bytes.NewReader(bad), &obj) == nil {
			t.Fatal("invalid length")
		}
	}
}
