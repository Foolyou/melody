package native

import "time"

func field(value object, name string) string {
	s, _ := value[name].(string)
	return s
}
func record(v any) object {
	m, _ := v.(object)
	return m
}
func array(v any) list {
	a, _ := v.(list)
	return a
}
func find(s object, collection string, id any) object {
	for _, item := range array(s[collection]) {
		o := record(item)
		if field(o, "id") == id {
			return o
		}
	}
	return nil
}
func grantsFor(a, s object) []list {
	kind := field(a, "type")
	switch kind {
	case "discover":
		var names []string
		for _, item := range array(s["bots"]) {
			b := record(item)
			if b["recovered"] == true || b["project"] != a["project"] {
				continue
			}
			for _, n := range array(b["nodes"]) {
				if n == a["node"] {
					names = append(names, field(b, "id"))
					break
				}
			}
		}
		bot := ""
		if len(names) == 1 {
			bot = names[0]
		}
		return []list{{"submit", a["draft"], a["node"], a["project"], bot, "history", ""}}
	case "send", "history", "check":
		c := find(s, "sessions", a["session"])
		if c == nil {
			return nil
		}
		if kind == "check" {
			var grants []list
			for _, node := range array(a["nodes"]) {
				grants = append(grants, list{"check", node, c["project"], c["bot"], a["version"]})
			}
			return grants
		}
		mode, text := a["mode"], a["text"]
		if kind == "history" {
			mode, text = "history", a["external"]
		}
		return []list{{"submit", c["id"], c["node"], c["project"], c["bot"], mode, text}}
	case "manage":
		machine := find(s, "machines", a["node"])
		if machine == nil {
			return nil
		}
		info := record(machine["info"])
		return []list{{"device", a["node"], info["profile"], info["projects"], info["native"], info["write"], machine["fingerprint"]}}
	case "retry", "steer", "stop", "answer":
		work := find(s, "work", a["run"])
		if work == nil {
			return nil
		}
		if kind == "retry" {
			if field(work, "version") != "" {
				return []list{{"check", work["node"], work["project"], work["bot"], work["version"]}}
			}
			parent := find(s, "work", work["parent"])
			if work["step"] == nil || parent == nil {
				return nil
			}
			return []list{{"step", work["step"], parent["bot"], work["project"]}}
		}
		control := object{"kind": kind}
		var ask any
		if kind == "steer" {
			control["text"] = a["text"]
		}
		if kind == "answer" {
			reply := object{"requestId": a["requestId"], "accept": a["accept"]}
			if a["answers"] != nil {
				reply["answers"] = a["answers"]
			}
			control["reply"] = reply
			ask = find(s, "sessions", work["session"])["ask"]
		}
		grants := []list{{"control", work["session"], work["node"], work["project"], work["bot"], work["id"], control, ask}}
		if kind == "answer" && a["accept"] == true {
			for _, item := range array(work["plan"]) {
				project := field(find(s, "bots", record(item)["bot"]), "project")
				grants = append(grants, list{"step", item, work["bot"], project})
			}
		}
		return grants
	}
	return nil
}

func (d *device) pack(call, scope object) (object, string, error) {
	grants := []string{}
	space := field(call, "space")
	if call["type"] == "action" {
		input := record(call["input"])
		space = field(input, "space")
		if space == "" || field(scope, "id") != space {
			return nil, "", invalid
		}
		for _, grant := range grantsFor(record(input["action"]), scope) {
			hash, err := digest(grant)
			if err != nil {
				return nil, "", err
			}
			grants = append(grants, hash)
		}
	}
	content, err := digest(call)
	if err != nil {
		return nil, "", err
	}
	n, now := nonce(), time.Now().UnixMilli()
	raw, err := canonical(list{"melody-device-v1/ES384", space, d.ID, n, now, content, grants})
	if err != nil {
		return nil, "", err
	}
	signature, err := sign(d.Signing, raw)
	if err != nil {
		return nil, "", err
	}
	proof := object{"client": d.ID, "nonce": n, "time": now, "content": content, "grants": grants, "signature": signature}
	data, err := seal(d.Seed, "client-v3-request", object{"call": call, "proof": proof})
	if err != nil {
		return nil, "", err
	}
	return object{"route": d.Route, "data": data}, n, nil
}
