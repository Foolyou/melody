# Melody

用 iPhone 或 Mac 追踪多个项目、追加要求、批准或拒绝操作。项目 Bot 分别保存背景与决定，主 Bot 可以提出跨项目、跨设备的计划，等你确认后再执行。

这版使用**原生 iOS 与 macOS 客户端**。两端分别配对，Mac 不提供本机 Manager 管控。本机 Server 保管已授权的工作记录和调度信息。每台执行设备上的 Manager 负责调用本机 Codex。Server 与中继均不分发网页，浏览器配对已停用。

[原生 iOS 需求](https://github.com/Foolyou/melody/wiki/原生-iOS-客户端/2b10fb1d3674f54507d7ec20e33f2bf4981dcea7) · [iPhone 安装](docs/ios.md) · [Mac 安装与快捷键](docs/macos.md) · [部署与权限](docs/operations.md) · [密钥与恢复](docs/security.md) · [桌面会话支持范围](docs/desktop-codex.md)

## 在 Windows 本机启动

准备 Node.js 24.15 或更高版本、Git、系统自带的 Windows PowerShell 和支持[文件权限控制](docs/security.md#windows-文件权限)的本地文件系统。Node.js 的加密库必须支持 X25519MLKEM768 和 ML-DSA-65。升级已有开发版前请先看[迁移和回退](docs/security.md#升级与回退)。

在执行设备上安装并登录 Codex，确认当前终端能运行 `codex --version`。没有 Codex 也能管理设备、查看已同步历史和执行内置 Git 版本检查。本机服务无需安装 Xcode 或 Go。

先在仓库目录构建，再选择客户端能直接访问的可信局域网或 VPN 地址。不要把端口直接暴露在公网。

```powershell
npm ci --ignore-scripts
npm run build
$listen = Read-Host '本机局域网地址'
npm start -- --listen $listen --require-pq
```

默认端口为 7443。省略 `--listen` 时仅监听回环地址。跨设备只需配置[中继或私网直连](docs/operations.md#公网只开放中继的-443)。密钥和状态默认放在当前用户主目录的私有 `.melody` 目录。停止服务用 `Ctrl+C` 或在另一终端执行 `npm stop`。指定过 `--state` 时，停止和配对命令使用同一目录。

## 在 iPhone 和 Mac 间接续

1. 按[手机](docs/ios.md)或[桌面](docs/macos.md)安装说明打开 Melody，选择「中继」输入 `https://<中继域名>`，或选择「直连」输入 `https://<电脑私网地址>:7443`。只有使用私网时才需要能直达电脑。再填入从可信终端独立取得的 8 组**协调端指纹**、10 位一次性配对码和设备别名。协调端指纹与证书 SHA-256 指纹不同。核验通过后才会发送加密的配对材料。
2. 首位管理端可以在可信的 iPhone 或 Mac 上建立。终端配对码拥有所有空间权限，10 分钟内仅可用一次。需要重新生成时，在同一台电脑的交互终端运行 `npm run pair`。用「管理 → 邀请客户端加入此空间」添加范围受限的设备，在 10 分钟内核对新设备展示的指纹并确认。
3. 在「管理 → 执行设备」核对 Manager 终端的设备指纹和项目代号，确认接入。需要调用 Codex 时另行开启「允许向模型发送内容」。首次试用可用空白的 `inbox` 项目。默认关闭项目写入和原生历史读取。
4. 在 iPhone 的「会话」点加号，或在 Mac 按 `⌘N`，新建独立会话或选择 Bot。进入原会话可以补充要求、请求中止或查看结果。「待办」集中显示审批、输入和状态待核对的任务。网络中断后先在「管理 → 操作回执」核对，再看原会话的实际执行结果。

**从 Melody 发起的任务**由原电脑上的 Manager 持续运行。电脑端没有 Melody 网页。已有 Codex 桌面对话可按项目授权导入和更新历史，实时接管、回写与桌面接续仍有[已知限制](docs/desktop-codex.md)。不要为接续同一工作重复启动任务。

## 管理多个项目

| 目标 | 在 iPhone 或 Mac 上操作 |
| --- | --- |
| 保存背景与决定 | 新建 Bot，选定承载设备、项目和允许的协作范围，填写项目记忆。 |
| 协调多个项目 | 在「Bot」设为主 Bot，配置允许委派的对象。使用「规划与委派」，核对计划、设备、项目和依赖后确认。 |
| 介入其中一步 | 从执行记录进入子会话，补充要求、处理审批或中止，再返回原对话查看汇总。 |
| 保持独立或调整归属 | 新建会话时选择直接使用 Codex。关闭「保持独立会话」后，唯一匹配的 Bot 可自动关联。之后可在「会话设置」手动调整。 |
| 切换主对话 | 在「会话设置」设为主会话或取消。其他会话中的工作保留。 |
| 验证同一版本 | 在多台设备同一项目代号下准备 Git 仓库，使用输入框旁的加号进入「跨设备验证版本」，提交完整哈希和目标设备。 |

接入其他设备、为 Manager 指定真实项目和配置证书见[部署说明](docs/operations.md)。配对后默认自动选路，优先使用经核验的直连地址，网络不通时改走中继，恢复后切回。可在「管理 → 连接与身份」指定「仅直连」或「仅中继」。身份异常时停止使用异常路径，在可信终端复核。无论哪种方式，可信协调端仍需在线。

## 开发与检查

协调端和 Manager 使用 TypeScript、Node.js 与 SQLite。iOS 与 macOS 界面使用 SwiftUI，通过编入应用的 Go 通信模块连接服务。前台用加密的状态查询与长轮询同步。Manager 主动建立 WSS 连接，以本地标准输入输出接入 Codex 的 `app-server`。

准备 Go 1.27.5，执行以下检查。已启用[工具链自动选择](https://go.dev/doc/toolchain)时可自动下载相应版本。

```sh
npm ci --ignore-scripts
npm run verify
```

用 `npm run ci:plan` 查看改动会触发的检查，`npm run preview:icon` 预览图标。快速原生测试、完整检查、历史结果和耗时查询见[开发验证与交付](docs/ci.md)。

检查包含隐私扫描、流程测试、图标、格式、类型、构建、服务测试和原生通信联调。自动化使用合成数据和受控执行器，无须模型或 Apple 账号。原生 UI 测试使用 Apple 芯片 Mac 上的 Xcode，命令及标准托管构建见 [iOS](docs/ios.md) 和 [macOS](docs/macos.md)。真实 Codex、真机和云部署单独验收。

提交前运行 `node scripts/privacy.mjs --staged`。可用 `node scripts/privacy.mjs --stdin` 检查待发布的说明，不要提供真实凭据、私人内容或设备标识。

## 参与开发

[Wiki](https://github.com/Foolyou/melody/wiki) · [提出变更](https://github.com/Foolyou/melody/issues/new/choose) · [查看 PR](https://github.com/Foolyou/melody/pulls) · [协作规约](AGENTS.md)

Wiki 定义预期行为，代码反映实际实现。需求的讨论与决策留在 Issue，代码变更通过 PR 合入 `main`。
