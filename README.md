# Melody

在 Windows 上管理多个 Codex 项目，把工作交给本机或已授权的 Linux 执行端。离开电脑后，可以用已有的 Android 或 iPhone 客户端跟进会话、补充输入和处理审批。

[当前只开发 Windows 和 Linux](https://github.com/Foolyou/melody/wiki/MVP-需求基准#当前开发范围)。Windows 提供 Rust + NSH 原生桌面应用和命令行工具。Linux 已支持命令行、Server 和[无界面 Manager](https://github.com/Foolyou/melody/issues/47)，桌面应用尚未实现。移动端保留现有功能和兼容性检查。

当前为测试版本。Windows 安装包未做发布签名，Android 使用测试签名。[iPhone](docs/ios.md) 通过 TestFlight 内测。请先用虚构项目试用。首版验收条件和记录见[首版实施与验收](https://github.com/Foolyou/melody/wiki/首版实施与验收)和 [#3](https://github.com/Foolyou/melody/issues/3)。

## 先跑通两个项目

1. 安装 Windows x64 包，打开 Melody。为这个客户端创建至少 10 个字符的主密码。另一个设备会独立设置自己的主密码。
2. 选择「创建工作站」。希望同一局域网里的手机接入时，先开启「允许局域网接入」。可点「用两个虚构项目体验」熟悉界面。要用实际 Codex，在尚未初始化的工作站中每行填一个允许它访问的测试目录，再点「创建工作站」。真实执行需要可用且已登录的 `codex.exe` 和受支持的 Windows 执行隔离环境。
3. 在 Windows 的「管理」里选择「添加设备」。在手机点「连接已有工作站」，扫码或输入一次性邀请码，点「请求加入」。短暂切到其他应用再返回可继续填写。锁定、过期或进程被回收时需重新获取邀请码。
4. 在两端比对手机显示的设备指纹。核对项目、能力、有效期后，选择「仅查看」或「授予操作权限」。处理审批需要后者。仅将管理员权限授予自己信任的管理设备。
5. 打开两个项目，分别发起工作。在手机「收件箱」核对 Space、项目、执行设备、操作和工作目录，再批准一次或拒绝。若显示待确认，恢复连接后核对原记录，避免重复提交。回到 Windows 打开原会话查看结果。

在虚构项目里发送「请审批生成测试报告」。演示执行器只变更隔离的示例记录。可在手机批准后查看报告结果，或选择拒绝并核对会话显示已停止。

已有工作站时，Windows 也可直接选择「连接已有工作站」。Android 和 iPhone 只作为客户端使用。管理页能查看授权内的设备和连接，用户持有的权限决定能否管理设备。手机不能远程启停主机服务或浏览主机文件。

## Windows 工作区

- 左栏可以收起、拖动调宽。会话、项目和管理页可使用多个标签。每个窗口按自己的宽度切换布局，窄窗口保留会话与输入框。
- `Ctrl+B` 切换侧栏，`Ctrl+K` 搜索，`Ctrl+Tab` 切换标签，`Ctrl+Shift+N` 在新窗口打开当前内容，`Ctrl+L` 锁定所有窗口。
- 其他设备的草稿保留独立副本。原轮次变化后，需明确选择要把草稿发到哪一轮。锁定后重新解锁，打开原会话可查看已保存的草稿。
- 项目 Bot 可保存背景与已确认决定。主 Bot 在同一 Space 内委派项目，先核对各自收到的内容。审核步骤与依赖关系后再执行。额外的 Windows Manager 仅承接经过授权的版本检查。
- 已有 Codex 桌面对话只在授权项目范围内发现和关联。请优先从 Melody 发起需要途中介入的工作。另一个运行时正在执行的回合不能保证接管。

## CLI 和后台进程

### Windows

在安装目录或独立 CLI 的解压目录打开 PowerShell。默认安装目录为 `%LOCALAPPDATA%\Programs\Melody`。首次直接运行 `.\melody.exe` 可进入向导。使用默认实例时，GUI 和 CLI 共用本机工作站，但需要分别解锁。以下命令只读状态。

```powershell
.\melody.exe --lang zh status
.\melody.exe --json manager status
.\melody.exe --json server status
.\melody.exe sessions
```

在新实例使用示例数据，可以独立演练初始化、配对和停服。该例允许局域网接入，请仅在可信网络中运行。在新设备提交加入请求后再执行确认命令，并比对指纹。

```powershell
.\melody.exe --instance practice init --demo --lan
.\melody.exe --instance practice invite
.\melody.exe --instance practice confirm --minutes 30
.\melody.exe --instance practice sessions
```

退出 GUI 会保留后台工作。升级或卸载前，等待执行中的任务完成，退出界面，然后分别停止本机的每个实例。示例实例的停服命令如下。

```powershell
.\melody.exe --instance practice manager stop
.\melody.exe --instance practice server stop
```

- 再次启动该实例时先用 `server start`，再用 `manager start`。命令保留相同的 `--instance practice`。自启由用户为每个服务分别选择。卸载保留加密工作区。
- `melody completions powershell` 输出补全脚本。`melody monitor` 管理限时、可撤销的本机会话状态查询授权。自动化凭据不能读取历史或代替审批。
- 交互使用时按提示输入主密码和邀请码，避免复制到共享剪贴板。恢复材料、邀请和 Server 接入文件均按秘密保管，避免出现在命令行、聊天、截图或版本库中。按 `melody backup --help` 操作，将恢复材料独立离线保管。恢复时仍须由可信 Manager 确认最新状态。
- 远程部署时，只向公网提供 Server 的业务端口。Manager 和客户端向外连接。由可信渠道分发 `server export` 产生的接入文件，在新工作站使用 `init --endpoint` 指定文件路径。身份校验失败时，核对原始接入文件与可信来源。不要通过改用其他传输方式绕过校验。

### Linux

在仓库根目录用默认配置构建 CLI，查看 Manager 和 Server 的命令。以下命令不会初始化实例或启动服务。

```sh
cargo build --locked -p melody
./target/debug/melody manager --help
./target/debug/melody server --help
```

Manager 需要由 systemd 提供实例凭据。只部署 Server 时，用 `cargo build --locked -p melody --no-default-features` 构建，不包含 Manager。

## 构建与验证

应用与服务采用 Rust 工作区，Windows、Android 和 iPhone 使用 NSH。日常开发先[检查改动或只复测已有产物](docs/build.md)。构建入口与依赖版本见[验证工作流](.github/workflows/verify.yml)。Windows 安装包由 [package-windows.ps1](scripts/package-windows.ps1) 生成，Android 两种 ABI 分别由 [package-android.ps1](scripts/package-android.ps1) 打包和签名。移动端日常交互优先在授权的[台架真机](docs/build.md#台架真机)复验。按目标 ABI 选择 APK，分开记录打包、安装和实际运行结果。

暂存改动后，用 `node ci/quick.mjs` 获取本地反馈。Windows 上加 `--app` 复测客户端。日常 CI 只用 Linux 和 Windows。iOS 项目与语法在 Linux 检查，原生编译、模拟器、签名和真机交互见 [iPhone 发布验收](docs/ios.md#构建和排错)。

[候选验收记录](docs/verification.md) · [真机与公网复验](docs/public-transport.md) · [通信协议](docs/wire.md) · [需求 Wiki](https://github.com/Foolyou/melody/wiki) · [提出变更](https://github.com/Foolyou/melody/issues/new/choose) · [查看 PR](https://github.com/Foolyou/melody/pulls) · [协作规约](AGENTS.md)

Wiki 定义预期行为，代码反映实际实现。需求的讨论与决策留在 Issue，代码变更通过 PR 合入 `main`。
