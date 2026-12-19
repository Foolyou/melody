# Melody

离开电脑以后，打开浏览器就能继续和同一个 Bot 聊天。电脑运行本地 Codex，空闲时开始新一轮，工作时收到的补充消息通过 `turn/steer` 插入当前任务。Bot 用 `send_message` 发回完整消息。

## 当前基准

[Melody Pocket](pocket/) 是当前唯一开发基准。浏览器和电脑端负责加解密，中继通过 WebSocket 实时转发密文，不保存聊天历史。电脑保存对话并在重连后补发。

**安全边界**：转发服务按不可信处理。当前网页由同一服务提供，仍须信任网页发布方。服务器被控制后可能下发恶意脚本，读取消息或冒用配对身份。本机数据库含明文，模型服务会处理输入。此版本限个人聊天，未开放电脑控制。

- [安装、配对与验证](pocket/README.md)
- [产品基准](https://github.com/Foolyou/melody/wiki/MVP-需求基准) · [安全与信任边界](https://github.com/Foolyou/melody/wiki/安全与信任边界) · [交付流程](https://github.com/Foolyou/melody/wiki/验证与交付流程)
- [基准切换记录](https://github.com/Foolyou/melody/issues/58) · [旧版源码快照](https://github.com/Foolyou/melody/tree/b4aa1fa)

旧版原生客户端、工作区服务与安装包已退役。现有 Pocket 配置和数据库继续使用。旧工作区数据没有自动迁移路径，请保留原备份。
