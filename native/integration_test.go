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
	t.Cleanup(ResetConnections)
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
	watch := object{"type": "watch", "space": space, "revision": current["revision"]}
	if call(watch, nil, 200)["changed"] != true {
		t.Fatal("missed changes during transport switch")
	}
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
	checked := call(object{"type": "state", "space": other["id"], "session": ""}, nil, 200)
	separate := record(checked["space"])
	if separate["id"] != other["id"] || len(array(separate["machines"])) != 0 || len(array(separate["bots"])) != 0 {
		t.Fatal("space selection mixed identities")
	}
	exchange(t, input{Device: phone.Device, Call: object{"type": "state", "space": other["id"], "session": ""}}, 403)
	exchange(t, input{Device: phone.Device, Call: object{"type": "watch", "space": other["id"], "revision": checked["revision"]}, Remote: true}, 403)
	createBot := func(name string, partners list) object {
		return action(object{
			"type": "saveBot", "bot": "", "name": name, "project": "garden", "host": node,
			"nodes": list{node}, "preferred": "", "requires": list{}, "partners": partners, "persona": "", "memory": "红茶 🍃",
		})
	}
	partner := createBot("质检", list{})
	bot := createBot("茶园", list{partner["id"]})
	action(object{"type": "primary", "bot": bot["id"]})
	created := action(object{"type": "session", "node": node, "project": "garden", "bot": bot["id"], "name": "春季计划", "independent": false})
	session := field(created, "id")
	scope = record(state(session)["space"])
	send := object{"type": "send", "session": session, "text": "检查 🍵 < & >，再给出结论", "node": "", "requires": list{}, "mode": "chat"}
	key := nonce()
	f.request("impostor", "")
	mutate(send, key, 503)
	remote = false
	if call(object{"type": "receipt", "request": key, "space": space}, nil, 200)["recorded"] != false {
		t.Fatal("operation went through replacement relay")
	}
	if count, _ := f.request("restore", ""); count != 0 {
		t.Fatal("execution through replacement relay")
	}
	remote = true
	f.request("loseResponse", "")
	mutate(send, key, 503)
	remote = false
	run := field(wait(session, "running"), "current")
	if run == "" || field(mutate(send, key, 200), "id") != run {
		t.Fatal("idempotency")
	}
	if call(object{"type": "receipt", "request": nonce(), "space": space}, nil, 200)["recorded"] != false {
		t.Fatal("missing request returned a receipt")
	}
	if call(object{"type": "receipt", "request": key, "space": space}, nil, 200)["recorded"] != true {
		t.Fatal("receipt")
	}
	if count, _ := f.request("reconnected", ""); count != 1 {
		t.Fatal("unexpected execution count after lost response")
	}
	remote = true
	if field(mutate(send, key, 200), "id") != run {
		t.Fatal("recorded request changed after reconnect")
	}
	remote = false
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
	f.request("plan", field(partner, "id"))
	remote = true
	plan := field(action(object{"type": "send", "session": session, "mode": "plan", "text": "确认计划后执行", "node": "", "requires": list{}}), "id")
	ask := record(wait(session, "approval")["ask"])
	accept := object{"type": "answer", "run": plan, "requestId": ask["id"], "accept": true}
	first := record(array(find(scope, "work", plan)["plan"])[0])
	goal := first["goal"]
	first["goal"] = "被替换的步骤"
	mutate(accept, nonce(), 409)
	if count, _ := f.request("count", ""); count != 2 {
		t.Fatal("invalid plan executed")
	}
	first["goal"] = goal
	action(accept)
	mutate(accept, nonce(), 409)
	for index := 0; index < 2; index++ {
		end := time.Now().Add(7 * time.Second)
		for {
			scope = record(state(session)["space"])
			children := array(find(scope, "work", plan)["children"])
			if len(children) == 2 && find(scope, "work", children[index])["phase"] == "running" {
				child := find(scope, "work", children[index])
				if child["bot"] != []any{partner["id"], bot["id"]}[index] {
					t.Fatal("unexpected step recipient")
				}
				count, _ := f.request("finish", field(child, "id"))
				if count != 3+index {
					t.Fatal("dependency order violated")
				}
				break
			}
			if time.Now().After(end) {
				t.Fatal("missing planned step")
			}
			time.Sleep(80 * time.Millisecond)
		}
	}
	wait(session, "completed")
	task := field(action(send), "id")
	wait(session, "running")
	action(object{"type": "stop", "run": task})
	wait(session, "stopped")
	action(object{"type": "revokeClient", "client": phone.Device.ID})
	exchange(t, input{Device: phone.Device, Call: read}, 401)
	exchange(t, input{Device: phone.Device, Call: read, Remote: true}, 502)
	remote = false
	f.request("restart", "")
	wait(session, "stopped")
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

func TestEnrollmentProofRequiresBothSignaturesAndTheLiveConnection(t *testing.T) {
	_, boot := start(t)
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	n := nonce()
	var proof identityProof
	state, err := post(ctx, boot.Server, "/v3/identity", "", "", object{"purpose": "pair", "nonce": n}, &proof)
	if err != nil {
		t.Fatal("identity challenge")
	}
	binding, err := exporter(state)
	if err != nil {
		t.Fatal("exporter unavailable")
	}
	if _, err := proof.validate(boot.Pin, n, binding); err != nil {
		t.Fatal("valid challenge rejected")
	}
	if _, err := proof.validate(boot.Pin, n, enc.EncodeToString(random(32))); err == nil {
		t.Fatal("cross-channel proof accepted")
	}
	if _, err := proof.validate(boot.Pin, nonce(), binding); err == nil {
		t.Fatal("old challenge accepted")
	}
	for _, which := range []string{"ec", "pq", "expiry", "relay", "key"} {
		modified := proof
		switch which {
		case "ec":
			modified.Signatures.EC = enc.EncodeToString(random(96))
		case "pq":
			modified.Signatures.PQ = enc.EncodeToString(random(len(bytesOf(proof.Signatures.PQ))))
		case "expiry":
			modified.Statement.Expires = time.Now().Add(-time.Minute).UnixMilli()
		case "relay":
			modified.Statement.Relay = nil
		case "key":
			modified.Statement.Coordinator.PQ = enc.EncodeToString(random(100))
		}
		if _, err := modified.validate(boot.Pin, n, binding); err == nil {
			t.Fatal("modified challenge accepted", which)
		}
	}
	if _, err := post(ctx, boot.Server, "/v3/pair", "", "", object{}, &packet{}); err != invalid {
		t.Fatal("pair cannot bootstrap TLS")
	}
	if _, err := post(ctx, boot.Server, "/v3/identity", "", enc.EncodeToString(random(32)), object{}, &packet{}); err != invalid {
		t.Fatal("credential sent before identity verification")
	}
}

func TestRequestChannelSeparationAndReplay(t *testing.T) {
	_, boot := start(t)
	d := exchange(t, boot, 200).Device
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	call := object{"type": "state", "space": "", "session": ""}
	parcel, n, err := d.pack(call, nil)
	if err != nil {
		t.Fatal("pack")
	}
	roundTrip := func(expected int) {
		t.Helper()
		var response packet
		if _, err := post(ctx, d.Server, "/v3/packet", d.Peer, d.Token, parcel, &response); err != nil {
			t.Fatal("roundtrip")
		}
		var reply object
		if open(d.Seed, "client-v3-request", response.Data, &reply) == nil {
			t.Fatal("cross-direction replay")
		}
		if open(d.Seed, "client-v3-response", response.Data, &reply) != nil || reply["nonce"] != n {
			t.Fatal("invalid response")
		}
		status, err := reply["code"].(json.Number).Int64()
		if err != nil || int(status) != expected {
			t.Fatal("response code differs")
		}
	}
	roundTrip(200)
	roundTrip(409)
	if _, err := post(ctx, d.Server, "/v3/packet", d.Peer, enc.EncodeToString(random(32)), parcel, &packet{}); err != httpStatus(401) {
		t.Fatal("wrong session accepted")
	}
	if _, _, err := d.pack(object{"type": "action", "input": object{"space": "first"}}, object{"id": "second"}); err == nil {
		t.Fatal("signed for another space")
	}
}
