# Melody Pocket

适用于个人使用的一个 Bot、一台常在线的 Windows 电脑和配对浏览器。电脑主动连接自托管中继，浏览器通过 Authelia 登录后配对。

## 准备

- 电脑安装 Node.js 24、PowerShell 7 和已登录的 Codex CLI。在本目录运行 `npm ci --ignore-scripts`。使用支持 app-server、动态工具和插话的 CLI。可用 `POCKET_CODEX` 指向可信可执行文件。
- 服务器使用 Node.js 24、systemd、Caddy 和已配置的 Authelia。准备专用 HTTPS 来源。下文地址均为示例。
- 已有 Pocket 用户保留当前用户目录下的 `.melody-pocket` 和现有服务环境。先停止旧进程，再从新目录启动。不要让两个进程共用一份数据库。不要将私有配置复制进仓库。

## 首次部署

1. 在 Windows 下运行 `./configure-relay.ps1 -Origin https://chat.example.org`。有非默认端口时一并填写。脚本用当前 Windows 账户保护机器令牌和配对码。将输出的机器令牌摘要通过私有部署渠道写入服务环境，不要贴到 Issue。
2. 在服务器的 `/opt/melody-pocket/current` 放置 package.json、package-lock.json、relay.mjs、ticket.mjs 和 web 目录，运行 `npm ci --omit=dev --ignore-scripts`。按 [服务单元](melody-pocket.service) 提供 Node 可执行文件，或调整路径。仅服务管理员可写程序文件。
3. 在仅 root 可读的 `/etc/melody-pocket.env` 设置 `PUBLIC_ORIGIN`（与电脑配置一致，不含尾斜杠）、`BOT_HASH`（机器令牌摘要）和 `AUTH_USER_HASH`（指定 Authelia 用户名原文按 UTF-8 计算的 SHA-256 小写十六进制摘要）。安装并启动服务单元。中继只监听 Unix 套接字。
4. 在 Caddy 的服务环境设置 `AUTHELIA_UPSTREAM`，指向受信的 Authelia 内部地址。在专用站点的 route 中导入 [pocket.caddy](pocket.caddy)。仅允许受信代理访问套接字。代理必须剥离外部身份头，认证后写入 Remote-User。不要记录请求体、Cookie 或授权头。先验证 Caddy 配置再重载。
5. 确认匿名访问 `/pocket/` 会跳到登录页，伪造的身份头无效，非指定账号不能访问。公开扫码准备页不返回配对密钥。机器连接和邀请签发使用独立令牌。

## 使用与撤销

在电脑上运行 Remote.cmd，保持联网且不休眠。运行 RemotePair.cmd，用系统相机扫码，在常用浏览器登录。也可打开 `https://chat.example.org/pocket/`，在电脑选择手动配对。二维码两分钟内只能兑换一次，刷新替换旧码，关闭窗口不会提前撤销。不要分享二维码或配对码。

StopRemote.cmd 停止 Bot。浏览器断开配对会清除本地密钥与待发消息，退出 Authelia 需单独操作。失窃时先停机、撤销登录，轮换机器令牌和共享配对码，更新服务端摘要并重启，只重新配对可信设备。保留原数据库目录。已取得的历史副本无法收回。

## 安全与验证

- [安全边界](https://github.com/Foolyou/melody/wiki/安全与信任边界)涵盖网页发布风险、共享密钥和模型服务。浏览器持有不可导出的派生密钥及加密待发队列。电脑的 messages.sqlite 含明文和会话标识，请保护本机账户和磁盘。
- 断线时浏览器会暂存消息，重新打开或重连后继续发送。电脑收到后先写数据库，未确认的投递需要人工核实。两端时钟应保持准确。
- `npm test` 使用模拟 Codex、临时密钥和回环网络。Windows 上安装桌面 Chrome 后运行 `npm run test:outbox`。联调真实模型前另行确认数据范围及额度，使用独立测试会话。
