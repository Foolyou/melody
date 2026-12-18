# 构建与复测

[验收规则](https://github.com/Foolyou/melody/wiki/验证与交付流程) · [工作流](../.github/workflows/verify.yml) · [iPhone](ios.md)

## 快速反馈

在仓库根目录暂存这次的改动后执行。工具不会提交、推送、装包或切换设备。

```powershell
node ci/quick.mjs
node ci/quick.mjs --app
```

两条命令选一条。第二条额外运行 Windows 客户端的离线测试。首次使用先用 `./scripts/test-windows.ps1 -Mode Test -Package melody-app` 准备依赖，后续在同一工作树增量编译。需要实际打开应用时用下方开发版构建入口。

新建的 Windows 工作树可以运行 `node ci/quick.mjs --app --seed`。首次准备会把主工作树的第三方调试依赖和原生库复制到本地独立的 `target` 目录，再让 Cargo 检查输入并重编 Melody。只有在**确认主工作树及其构建目录可信**时才使用。主工作树需位于本地的 `origin/main` 提交、已完成客户端测试，两个工作树的依赖清单、锁文件、工具链和原生库编译脚本须一致。保留几 GB 可用空间。已有 `target`、自定义 Cargo 输出目录或 CI 环境不使用此选项。之后复测去掉 `--seed`。跨工作树不复制 Release、增量目录、应用程序或工作区 crate 的指纹。

默认比较 `origin/main` 与 HEAD 的共同祖先和当前暂存树。可在命令末尾追加基线提交，例如 `node ci/quick.mjs --app HEAD_SHA` 中把 `HEAD_SHA` 换为实际提交的十六进制前缀。工作区有未暂存或未跟踪文件时先整理，工具会在开始和结束时检查。自动并行运行补丁、暂存隐私、范围与台架保护测试，按范围追加 iOS 工程和测试脚本演练。失败时按输出中的检查名运行对应单项查看详情。

需要 Node.js、Python 3 和 Bash。Windows 下通过默认 WSL 发行版调用 Python 3 和 Bash。Linux 与 macOS 还会执行 Swift 与 C 语法检查。WSL 已安装 Swift 和 Clang 时可设置 `MELODY_CHECK_SWIFT=1` 启用相同检查。Linux CI 对受影响的提交始终执行语法检查。此命令只给出开发反馈，候选和发布分别验收。

## 本地开发

从仓库根目录运行。Rust 使用仓库锁定的工具链和 Cargo.lock。Windows 使用 PowerShell 7、Visual C++ x64 构建工具和 Perl。安装工具只在生成安装包时需要。

| 操作 | 命令 |
| --- | --- |
| 检查工作区，跳过安装包 | `./scripts/test-windows.ps1` |
| 生成开发版程序，跳过安装包 | `./scripts/test-windows.ps1 -Mode Build` |
| 只测一个 crate | `./scripts/test-windows.ps1 -Mode Test -Package melody-domain` |
| 检查代码规范 | `./scripts/test-windows.ps1 -Mode Lint` |
| 编译完整测试集 | `./scripts/test-windows.ps1 -Mode Compile` |
| 并行复测整个工作区，沿用已有编译结果 | `./scripts/test-windows.ps1 -Mode Test -Parallel` |
| 使用 Cargo 默认测试方式 | `./scripts/test-windows.ps1 -Mode Test` |
| 单独编译 Windows Release | `./scripts/package-windows.ps1 -CompileOnly` |
| 生成安装包和 CLI 压缩包 | `./scripts/package-windows.ps1` |
| 构建 Android 台架真机测试包 | `./scripts/package-android.ps1 -Abi arm64-v8a` |
| 构建 Android 模拟器测试包 | `./scripts/package-android.ps1 -Abi x86_64` |
| 复验已有真机 APK | `./scripts/test-android.ps1 -Abi arm64-v8a` |

开发版程序位于 `target/debug/`，安装包生成入口使用独立的 Release 配置。指定单个包时先核对其依赖，仅在需要时准备原生 OpenSSL。连续执行时使用相同的包选择、工具链和目标目录。Cargo 会检查输入变化，必要时重编译。依赖齐备后可加 `-Offline` 限制 Cargo 联网。Windows 打包使用 Inno Setup 7.1.1，可通过 `-Compiler` 指定 ISCC。候选验收会用 SHA-256 将 ZIP 中的 CLI 和安装后的两个程序与本次编译结果逐一比对。安装、升级和卸载测试只在一次性 Windows 环境执行。

`-Parallel` 只用于完整工作区。首次运行会下载并校验 [cargo-nextest 0.9.154](https://github.com/nextest-rs/nextest/releases/tag/cargo-nextest-0.9.154) 的 Windows x64 压缩包和程序，保存在项目的 `target/tools/`。以后使用已核验的程序，可加 `-Offline`。并行上限为四项，失败不自动重试。[文档测试](https://nexte.st/docs/running/)另用 `cargo test --workspace --locked --doc` 执行。普通 Cargo 模式和单包测试无需下载 nextest。

Android 使用 NSH 0.9.0、Android SDK 35、NDK 27.1.12297006。Windows 还需在 WSL 中安装 Linux NDK、Perl 和 Make。目标设备为 ARM64 时将 ABI 换为 `arm64-v8a`。两种 ABI 在独立工作区构建，同一目录的 NSH 临时文件不能并发写。复验命令默认读取 `artifacts/` 中对应架构的 APK，也可通过 `-Apk` 指定文件。传入 `-ExpectedSha256` 和构建时记录的摘要，可在复验前拒绝被替换的文件。复验核对架构、签名、权限、备份排除和构建路径。只有核对来源提交和文件摘要后才能把结果计入候选验收。设备安装与业务测试单独记录。

## 台架真机

日常交互优先用已获授权的 USB 真机。先核对来源提交、测试身份和签名。每个平台只连接一台授权测试机。保持屏幕解锁，不在手机上进行其他操作。测试机使用合成数据。下面的命令读取已安装的 Melody，保留原有数据和授权。测试脚本不会安装包、清库、输入密码、改权限或传输业务流量。

在本地 Python 3 环境中运行 [test-mobile.py](../scripts/test-mobile.py)。Android 需要 ADB、已启用 USB 调试的 ARM64 手机和可用的应用界面。iPhone 需要已受信任的设备、Apple USB 驱动和装有 `pymobiledevice3` 的本地 Python 环境。交互检查还要求开发者服务可用。已测试 Python 3.14 与 `pymobiledevice3` 11.77.5。工具不自动建立信任关系。

- Android 用本次构建记录的 SHA-256 设置 `MELODY_APK_SHA256`。从[打包脚本](../scripts/package-android.ps1)的输出取得，先核对原始 APK。脚本只使用 USB 硬件传输，模拟器同时在线也不会被选中。如果已配置 `ANDROID_SERIAL`，目标还须与它匹配。
- iPhone 从内部构建记录核对 App 的产品标识、版本和构建号。在本地进程环境设置 `MELODY_IOS_BUNDLE_ID`、`MELODY_IOS_VERSION` 和 `MELODY_IOS_BUILD`。勿将本机配置写入仓库。使用 [TestFlight 或 Ad Hoc](ios.md) 已安装的对应版本。

```powershell
python -IB scripts/test-mobile.py android --sha256 $env:MELODY_APK_SHA256 --resume
python -IB scripts/test-mobile.py ios --version $env:MELODY_IOS_VERSION --build $env:MELODY_IOS_BUILD --resume
```

去掉 `--resume` 只核对安装版本。加上它会启动 Melody、按 Home 并返回，确认 Android 前台切换，或观察同一 iPhone 进程挂起、恢复，再检查原进程和可识别控件。建议从锁定页或配对页开始。在本机内存里读取必要的系统状态与界面树，结果只输出通过或脱敏的失败原因。设备不可用、版本不符、锁屏或无法确认控件时，记录未完成并排查，不能把这次运行计入交互验收。

对照改动补测具体行为，例如输入邀请码后切出再返回、退出后清空、重启锁定、使用相机、拒绝越权操作。分别记录设备平台、来源提交、安装版本、交互和实际网络结果。检查结束后撤销本次临时授权。无法使用真机时可以用独立模拟器定位问题，保留未覆盖项。常规 GitHub 作业只运行 `python -IB ci/mobile.test.py` 的合成测试。

## 从草稿到合入

1. 按[协作规约](../AGENTS.md)暂存、扫描和检查范围。草稿 PR 每次推送都会检查范围、隐私和补丁。涉及共享代码时还会编译和测试核心契约。涉及 iOS 时检查工程和测试流程。
2. 草稿的 **Draft feedback** 仅用于开发。转为待评审后查看 **Scope and privacy** 中的完整候选范围、复用作业链接和到期时间。后续推送仍按整个 PR 判断。文档改动不会覆盖此前改动所需的验证。
3. 合入前确认当前基线和最新提交的 **Verification** 通过，核对核心、Windows 工作区和安装、两种 Android ABI 及 iOS 可移植检查。对有包含关系的 PR 用 `git merge-base --is-ancestor` 核对提交和目标，逐项保留验收证据，仅对覆盖全部改动的最终候选运行完整验证。按 PR 模板记录耗时、复用和真机证据。

开发、草稿、待评审、合并后预热均使用 Linux 和 Windows。iOS 工程、Swift 语法、桥接头、资源与脚本验证在 Linux 执行。原生编译、模拟器、台架交互和内部签名单列到 [iOS 发布验收](ios.md#构建和排错)。对应平台的关键验收缺项时暂停该平台交付。共享协议、安全和数据保护的关键条件仍需在合入前验证。

复用限同仓库、同一 PR、同一基线下的祖先提交。每项检查对比完整输入，包括路径、文件内容、权限和相关构建配置。原作业和对应汇总都要成功，期限从来源运行创建时起算六小时。后续提交只能引用实际执行的作业，不能靠反复提交文档延长期限。编译缓存命中只省去部分编译时间，未取得合格结果的检查仍需运行。

### 排错

- **缺包或编译失败**　检查对应作业的工具链和缓存命中记录。Windows 和 Android 的原生库与 Cargo 中间文件分开缓存。本工作流仅对同仓库的分支启用缓存。主分支的依赖和缓存输入变化时按需预热 Linux 和 Windows，单独修改 Xcode 工程不会引发预热。预热不计入 PR 验收。缓存不含安装包、签名身份、设备数据库或完整用户目录。运行器镜像滚动更新时，同一标签下的机器可能分配到不同工具版本。此时保留各自的编译缓存，第一次会分别构建。
- **测试失败**　先看发生在编译、启动还是断言阶段。修复后推送，或在确定是环境故障后重跑失败作业。iOS 模拟器只对可确认的环境初始化失败重试一次。启动故障和用例开始前的无障碍服务初始化超时合计最多一次。跨作业重跑可恢复编译缓存，仍需重新生成临时测试产物。
- **结果不可信**　选择重新运行所有作业以强制执行候选所需的全部检查。相同输入仍可命中编译缓存。无法确认先前结果时重新执行。汇总时发现证据变化或超期会阻断通过。
- **iOS 待验**　按最近一次完整实测的 iOS 源码提交检查累计变动。使用本地 Mac 或[手动运行 Codemagic](ios.md#codemagic-手动验证)。两种路径均不可用或真机证据缺失时，保留当前测试版并列出待验项。
