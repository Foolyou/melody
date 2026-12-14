package native

import (
	"context"
	"encoding/json"
	"errors"
	"time"
)

type input struct {
	Server string  `json:"server,omitempty"`
	Name   string  `json:"name,omitempty"`
	Code   string  `json:"code,omitempty"`
	Pin    string  `json:"pin,omitempty"`
	Device *device `json:"device,omitempty"`
	Call   object  `json:"call,omitempty"`
	Scope  object  `json:"scope,omitempty"`
	Remote bool    `json:"remote,omitempty"`
	Mode   string  `json:"mode,omitempty"`
}

type output struct {
	Remote       bool    `json:"remote"`
	Code         int     `json:"code"`
	Message      string  `json:"message,omitempty"`
	Device       *device `json:"device,omitempty"`
	Value        object  `json:"value,omitempty"`
	RelayChanged bool    `json:"relayChanged,omitempty"`
}
type packet struct {
	Data string `json:"data"`
}

func problem(code int, message string) output { return output{Code: code, Message: message} }

var internalError = problem(503, "无法验证回复。请直连核对原操作，避免重复提交。")
var expired = problem(401, "配对已撤销或过期，请重新配对。")

func (in input) run(ctx context.Context) output {
	d := in.Device
	if d == nil && in.Call == nil {
		return enroll(ctx, in)
	}
	if !d.valid() || in.Call == nil {
		return problem(400, "无法识别设备配置。请重新配对。")
	}
	parcel, n, err := d.pack(in.Call, in.Scope)
	if err != nil {
		return problem(400, "操作与当前空间不匹配，请刷新。")
	}
	mode := in.Mode
	if mode == "" {
		if in.Remote {
			mode = "relay"
		} else {
			mode = "auto"
		}
	}
	if mode != "auto" && mode != "direct" && mode != "relay" {
		return problem(400, "未知连接方式。")
	}
	remote := mode == "relay" || mode == "auto" && d.Server == ""
	var response packet
	if !remote {
		if d.Server == "" {
			return problem(503, "没有已核验的直连地址。")
		}
		_, err = post(ctx, d.Server, "/v3/packet", d.Peer, d.Token, parcel, &response)
		if err == httpStatus(401) {
			return expired
		}
		if err != nil {
			if mode != "auto" || d.Relay == nil || !errors.Is(err, noRoute) {
				return problem(503, "直连中断或身份验证失败。请核对证书和操作回执。")
			}
			remote = true
		}
	}
	if remote {
		if d.Relay == nil {
			return problem(503, "没有已核验的中继。")
		}
		response.Data, err = d.tunnel(ctx, parcel)
		if errors.Is(err, unavailable) {
			return problem(502, "设备权限未确认，已隐藏工作内容。请切回直连核对。")
		}
		if err != nil {
			return problem(503, "中继连接或身份验证失败。请切回直连核对原任务。")
		}
	}
	var reply struct {
		Nonce string `json:"nonce"`
		Code  int    `json:"code"`
		Value object `json:"value"`
	}
	if open(d.Seed, "client-v3-response", response.Data, &reply) != nil || reply.Nonce != n || reply.Code < 200 || reply.Code > 599 || reply.Value == nil {
		return internalError
	}
	result := output{Code: reply.Code, Value: reply.Value, Remote: remote}
	if reply.Code == 401 {
		return expired
	}
	if reply.Code != 200 {
		result.Message = field(reply.Value, "error")
		return result
	}
	if in.Call["type"] == "state" {
		security := record(reply.Value["security"])
		space := field(in.Call, "space")
		session := field(in.Call, "session")
		if field(record(reply.Value["me"]), "id") != d.ID || security["pin"] != d.Pin || space != "" && record(reply.Value["space"])["id"] != space || session != field(record(reply.Value["focus"]), "id") {
			return internalError
		}
		intended := ""
		if d.Relay != nil {
			intended = fingerprint(d.Relay)
		}
		result.RelayChanged = field(security, "relayPin") != intended
		if result.RelayChanged && remote {
			return output{Code: 502, Message: "中继配置已变更。请从直连网络重新核对。", RelayChanged: true}
		}
	}
	return result
}

func Run(request []byte) (response []byte) {
	defer func() {
		if recover() != nil || len(response) == 0 {
			response, _ = json.Marshal(internalError)
		}
	}()
	var in input
	if len(request) > maxPacket || decode(request, &in) != nil {
		response, _ = json.Marshal(problem(400, "客户端请求格式无效。"))
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	response, _ = json.Marshal(in.run(ctx))
	return
}
