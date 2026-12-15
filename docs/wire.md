# Melody 端到端协议 v2

[通信与可靠投递](https://github.com/Foolyou/melody/wiki/通信与可靠投递) · [安全与信任边界](https://github.com/Foolyou/melody/wiki/安全与信任边界)

本文描述本分支的实现。正式启用前仍需独立协议评审。协议有三处独立版本号。

| 层次 | 字段和实现 | 兼容要求 |
| --- | --- | --- |
| 传输与路由 | [Frame、Op](../crates/transport/src/lib.rs)，版本 1 | IPC、QUIC、WSS 使用同一帧格式。单帧上限 4 MiB。Server 可看到路由、时间、长度和投递结果 |
| 混合密封 | [Envelope、SignedPayload](../crates/security/src/lib.rs)，版本 1 | 套件和收件密钥参与派生。签名同时校验 Ed25519 和 ML-DSA-65 |
| 端侧协议 | [Offer、Packet、Hello、Welcome](../crates/engine/src/link.rs)，[版本和编解码](../crates/engine/src/wire.rs) | 邀请前缀为 `M2`，Offer 和 Packet 版本均为 2。旧前缀、旧版本和其他业务编码均拒绝 |

## 配对与连接

1. 可信端发布 30 到 600 秒内有效的邀请。载荷去掉本机 IPC 地址，以独立随机秘密加密。邀请包含入口地址、证书摘要和秘密。索引与入网证明由不同标签派生。拥有邀请码的人能读取邀请并申请加入，应通过可信渠道传递。
2. 新设备固定入口证书摘要，验证邀请正文的地址、证书、版本和时效。在已授权端核对新设备的指纹、权限和有效期。仅知道邀请码、入口证书或路由标识都不能自行取得授权。
3. Client 用目标设备的 X-Wing 公钥密封 `hello/2`，提供 Space、时间、随机挑战和临时回复公钥。Manager 检查 Space 及 60 秒时间窗，向临时公钥密封 `welcome/2`。Client 核对预期 Manager 身份、挑战和有效期。
4. 会话有效期 300 秒。HKDF-SHA256 从回复中的 32 字节随机量派生上下行密钥。上下文按 `melody/channel/2/{space}/{channel}/{nonce}/{direction}` 编码，方向为 `request` 或 `response`，挑战为无填充 Base64URL。每次请求的序号必须等于上一序号加一，起始值 1。XChaCha20-Poly1305 使用独立随机 24 字节 nonce，附加数据为 `melody/2/{channel}/{seq}`。已建会话仍需逐次验证授权。
5. 临时回复密钥与会话密钥仅在内存使用。密封给长期设备密钥的首次请求与离线封包不具备同等的历史保密边界。失陷端、截屏以外的系统级取证和拒绝服务不在密码学保证内。

## 签名和编码

- [签名字节](../crates/security/src/lib.rs)从固定的 `SUITE` 字节串开始，按顺序追加用途、发送方 Public 的 Protobuf 字节、正文。每段前加 8 字节大端无符号长度。普通用途按 UTF-8 编码。混合封包使用套件、定长收件公钥、定长 KEM 密文和用途拼接为附加数据，以该数据的 BLAKE3 摘要的无填充 Base64URL 表示作为签名用途。
- [请求与回执](../crates/engine/src/wire/calls.rs)、[命令及审批](../crates/engine/src/wire/commands.rs)、[授权和视图](../crates/engine/src/wire/model.rs)以 Rust 中的 prost 声明、枚举数值及字段号为准。外部实现需复现本版本的编码顺序。Protobuf 本身不承诺通用规范编码。
- 接收端解码后重编码，逐字节核对。集合要求有序且唯一，映射按键排序。拒绝非最短整数、重复标量、未知字段、未知角色和空操作。可选能力集合区分未指定和显式空集。固定样本见[编码回归](../crates/engine/src/wire/tests.rs)。
- [可排队操作](../crates/domain/src/command.rs)限已读、草稿、创建会话和未指定运行轮次的发送。离线命令使用 `offline/2`，密封后上限 512 KiB。Manager 重新核对身份、授权版本、时效、目标和原命令记录。暂存回执不代表执行成功，结果未知时按原标识查证。

## 历史与实时预览

[历史声明](../crates/engine/src/replica.rs)用 `melody/projection/2` 签名，绑定 Space、收件设备、挑战、授权版本、修订、时间范围、增量基线、结果根和载荷摘要。传输 Protobuf 二进制原始字节。每页 384 KiB，一次投影最多 128 MiB，分页缓存共最多 256 MiB，声明有效期 180 秒。逐页校验设备、授权版本和偏移，完成整体验签、长度及摘要核对、增量重建、根与授权核对后才采用。超限会失败，应缩小同步范围。已保存检查点的摘要沿用固定字段顺序的本地序列化，保留旧数据校验能力。

[实时预览](../crates/engine/src/replica/live.rs)用 `melody/preview/2` 签名。绑定已验证视图和本次挑战，按会话、轮次、条目、偏移和前缀摘要续传。最多跟踪 64 项，单项预览和每批文本各限 256 KiB，按 UTF-8 字符边界截断。完整条目到达后才进入历史。预览丢失或过长时以之后同步的正式记录为准。

## 升级和回退

本次修改了端侧协议。先核对未完成操作，停用旧版本，用同一候选升级全部客户端与 Manager，重新生成邀请。旧实例中的待确认操作必须核对原记录，禁止换一个标识重新提交。测试时使用独立目录，保留原加密副本。需要回退时停用新实例，在原版本及其独立数据目录打开旧副本。没有跨版本数据恢复承诺，不允许两个版本同时写同一目录。
