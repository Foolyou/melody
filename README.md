# Melody

在电脑上给 Codex 布置工作，离开电脑后用手机查看进度、补充要求、批准或拒绝操作。回到电脑，继续同一个会话。工作空间里的主 Bot 可以协调多个项目，项目 Bot 各自保存背景与已确认的决定。

本版面向单用户，Server 部署在自己的电脑上。电脑和手机共用同一个 Web 客户端。每台执行工作的小型主机或电脑运行一个 Manager，Codex 的本机登录只留在执行设备上。

[需求基准](https://github.com/Foolyou/melody/wiki/MVP-需求基准/c523dbb582bc052538469c87ac510bd0269a369f) · [中继安全验收](docs/relay-verification.md) · [跨端验收](docs/security-verification.md) · [Codex 桌面会话支持范围](docs/desktop-codex.md) · [部署与安全](docs/operations.md) · [密钥、中继与恢复](docs/security.md)

## 在 Windows 本机启动

准备 Node.js 24.15 或更高版本和 Git。构建 Web 界面还需要 [Go 1.27.5](https://go.dev/doc/devel/release#go1.27.5) 或更新版本，用于编译浏览器内的 TLS 客户端。启用了[工具链自动选择](https://go.dev/doc/toolchain)时，首次构建可能需要联网下载。只运行 Manager 或中继时可用 `npm run build:node`，无需 Go。Node.js 的加密库需要支持 `X25519MLKEM768` 和 `ML-DSA-65`。Windows 需要内置 Windows PowerShell 和支持[文件权限控制](docs/security.md#windows-文件权限)的本地文件系统。更新已部署的开发版前，请先阅读[升级与回退](docs/security.md#升级与回退)。需要运行 Codex 时，在执行设备上安装并登录 Codex，确认当前终端能运行 `codex --version`。没有 Codex 时仍能配对浏览器、管理权限、查看已同步的会话和做 Git 版本检查。

在仓库目录执行以下命令。

```powershell
npm ci --ignore-scripts
npm run build
npm start
```

1. 在电脑打开 [本机入口](https://localhost:7443)。首次启动会生成本地 HTTPS 证书，核对证书 SHA-256 指纹与终端是否一致。长期使用建议配置受信任的证书。
2. 输入可信终端显示的 **协调端指纹** 和 10 位一次性配对码。指纹为 8 组十六进制字符，与 HTTPS 证书指纹用途不同。网页先验证协调端身份，再加密发送配对码。配对码有效期 10 分钟。过期、启动时没有交互终端或需要另一台管理端时，在同一电脑、同一目录的交互终端执行 `npm run pair`。它会向本机实例核对当前端口和证书指纹，再显示协调端指纹和管理端配对码。指定过 `--state` 时，生成配对码也要指定同一目录。
3. 在「设备」里核对 Manager 终端显示的设备指纹和项目目录代号，再确认接入。需要对话时单独勾选「允许调用 Codex」。这会允许将任务内容和相关项目上下文发送到本机配置的模型。初次体验可用空白的 `inbox` 目录，默认关闭项目写入和桌面会话读取。
4. 点「新建会话」选择「独立会话」，发送一个不涉及私人数据的简单问题。也可以先建项目 Bot，填入项目背景与已确认的决定。

前台运行时保持终端开启。按 `Ctrl+C`，或从本机另一终端运行 `npm stop` 停止服务。启动时指定过 `--state` 的实例需要用 `npm stop -- --state <目录>`。重启时沿用同一份状态目录。本机入口默认只接受回环连接。

## 从手机接着做

在可信局域网内，用 Windows 当前的局域网地址启动服务。先停掉上面的本机实例。PowerShell 会提示输入地址，地址只用于本次启动。

```powershell
$listen = Read-Host '本机局域网地址'
npm start -- --listen $listen
```

电脑和手机都用 `https://<本机局域网地址>:7443` 打开网页。切换地址后浏览器需要重新配对，原有工作仍在。确认手机访问的是自己的 Server，先核对证书。避免在公网直接开放端口。

1. 在电脑管理端进入「设备」→「配对浏览器」，为当前 Space 生成配对码。在手机输入电脑管理端显示的协调端指纹和配对码。手机验证通过后，对照两端显示的手机设备指纹，在电脑上点「核对指纹」确认。确认前手机无法查看工作内容，确认后仅能访问该 Space。
2. 手机打开会话列表，选择电脑上正在执行的会话。在「补充要求」中调整方向，或打开「待处理」回答问题和处理一次性审批。
3. 返回电脑，在原对话核对新增的要求、审批记录和结果。发出中止请求后以 Codex 返回的实际状态为准。

已有 VPN 能连到 Server 时沿用相同的 HTTPS 入口和配对流程。也可以在独立的测试环境试用[密文中继](docs/security.md#试用密文中继)。可信 Server 仍需在线，它保管完整历史，负责配对和调度。不要把它作为中继交给云服务商。证书需要覆盖实际访问的地址。接入第二台设备、指定项目目录和配置证书见[部署与安全](docs/operations.md)。

## 管理多个项目

| 想做的事 | 操作 |
| --- | --- |
| 记住每个项目的决定 | 为项目新建 Bot，选择承载设备、目录代号和允许使用的设备。把项目背景和「已确认的决定」保存在 Bot 设置里。 |
| 统一安排工作 | 为协调者勾选「设为空间主 Bot」，在设置中选择可协作的项目 Bot。使用「自主调度」发出目标，核对各步骤的设备、项目和依赖后点「确认并调度」。 |
| 介入其中一步 | 从原对话的调度进度进入子会话。补充要求、处理审批或请求中止，再返回发起会话查看进度和结果。 |
| 保留独立会话 | 可以直接创建独立会话。之后在「会话设置」中调整归属。项目目录只有一个获准匹配项时可自动关联，手动选择优先。 |
| 调整项目主对话 | 通过「会话设置」切换或取消主会话。浏览和处理其他会话不会中止原任务或切换主会话。 |
| 核对多台机器上的同一版本 | 在各设备的同一项目代号下准备对应的 Git 仓库。点「跨设备版本验证」，粘贴完整提交哈希并选择设备。离线或其他未执行项可单独补做。 |

**需要跨端介入时，请从 Melody 发起会话。** Codex 桌面客户端已有的对话可以按授权目录选择并只读导入。在管理端点「更新历史」可跟进后续消息。实时接管和回写原对话的限制见[桌面会话实测](docs/desktop-codex.md)。

## 开发与检查

项目使用 TypeScript、Node.js 内置 SQLite、React 和 Vite。浏览器经 HTTPS 交换加密请求，直连通过服务器发送事件获知变化，中继模式把查询和长轮询放在穿过 WSS 的内层 TLS 1.3 连接中。浏览器在独立 Worker 中运行 Go 标准库的 WebAssembly 版本，内层握手强制混合组。Manager 主动建立 WSS 连接，核验签名后接收任务。Codex 通过本机 `app-server` 的标准输入输出接入。

```sh
npm ci --ignore-scripts
npx --no-install playwright install chromium webkit
npm run format:check
npm run verify
```

Linux 首次准备 Playwright 环境时可能需要系统依赖，CI 使用 `playwright install --with-deps chromium webkit`。`npm run verify` 包括隐私扫描、Go 格式与静态检查、类型检查、构建、服务测试和浏览器测试。自动化套件使用临时状态和受控 Runtime，不消耗模型额度。真机和真实 Codex 路径单独验收。

提交前执行 `node scripts/privacy.mjs --staged`。可以通过标准输入把待发布的 Issue、PR 或日志摘要交给 `node scripts/privacy.mjs --stdin` 检查。不要粘贴真实凭据、项目私有内容或设备标识。

## 参与开发

[Wiki](https://github.com/Foolyou/melody/wiki) · [提出变更](https://github.com/Foolyou/melody/issues/new/choose) · [查看 PR](https://github.com/Foolyou/melody/pulls) · [协作规约](AGENTS.md)

Wiki 定义预期行为，代码反映实际实现。需求的讨论与决策留在 Issue，代码变更通过 PR 合入 `main`。
