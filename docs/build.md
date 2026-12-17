# 构建与复测

[验收规则](https://github.com/Foolyou/melody/wiki/验证与交付流程) · [工作流](../.github/workflows/verify.yml) · [iPhone](ios.md)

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
| 构建 Android 模拟器测试包 | `./scripts/package-android.ps1 -Abi x86_64` |
| 复验已有 APK | `./scripts/test-android.ps1 -Abi x86_64` |

开发版程序位于 `target/debug/`，安装包生成入口使用独立的 Release 配置。指定单个包时先核对其依赖，仅在需要时准备原生 OpenSSL。连续执行时使用相同的包选择、工具链和目标目录。Cargo 会检查输入变化，必要时重编译。依赖齐备后可加 `-Offline` 限制 Cargo 联网。Windows 打包使用 Inno Setup 7.1.1，可通过 `-Compiler` 指定 ISCC。候选验收会用 SHA-256 将 ZIP 中的 CLI 和安装后的两个程序与本次编译结果逐一比对。安装、升级和卸载测试只在一次性 Windows 环境执行。

`-Parallel` 只用于完整工作区。首次运行会下载并校验 [cargo-nextest 0.9.154](https://github.com/nextest-rs/nextest/releases/tag/cargo-nextest-0.9.154) 的 Windows x64 压缩包和程序，保存在项目的 `target/tools/`。以后使用已核验的程序，可加 `-Offline`。并行上限为四项，失败不自动重试。[文档测试](https://nexte.st/docs/running/)另用 `cargo test --workspace --locked --doc` 执行。普通 Cargo 模式和单包测试无需下载 nextest。

Android 使用 NSH 0.9.0、Android SDK 35、NDK 27.1.12297006。Windows 还需在 WSL 中安装 Linux NDK、Perl 和 Make。目标设备为 ARM64 时将 ABI 换为 `arm64-v8a`。两种 ABI 在独立工作区构建，同一目录的 NSH 临时文件不能并发写。复验命令默认读取 `artifacts/` 中对应架构的 APK，也可通过 `-Apk` 指定文件。传入 `-ExpectedSha256` 和构建时记录的摘要，可在复验前拒绝被替换的文件。复验核对架构、签名、权限、备份排除和构建路径。只有核对来源提交和文件摘要后才能把结果计入候选验收。设备安装与业务测试单独记录。

## 从草稿到合入

1. 按[协作规约](../AGENTS.md)暂存、扫描和检查范围。草稿 PR 每次推送都会检查范围、隐私和补丁。涉及共享代码时还会编译和测试核心契约。涉及 iOS 时检查工程和测试流程。
2. 草稿的 **Draft feedback** 仅用于开发。转为待评审后查看 **Scope and privacy** 中的完整候选范围、复用作业链接和到期时间。后续推送仍按整个 PR 判断。文档改动不会覆盖此前改动所需的验证。
3. 合入前确认候选的 **Verification** 通过。Windows 工作区和安装、两个 Android ABI、iOS 模拟器和无签名归档分别验收。按 PR 模板记录排队、执行、缓存和实际复用情况。发布前另行核对真机、网络和安全证据。

复用限同仓库、同一 PR、同一基线下的祖先提交。每项检查对比完整输入，包括路径、文件内容、权限和相关构建配置。原作业和对应汇总都要成功，期限从来源运行创建时起算六小时。后续提交只能引用实际执行的作业，不能靠反复提交文档延长期限。编译缓存命中只省去部分编译时间，未取得合格结果的检查仍需运行。

### 排错

- **缺包或编译失败**　检查对应作业的工具链和缓存命中记录。Windows 和 Android 的原生库与 Cargo 中间文件分开缓存。本工作流仅对同仓库的分支启用缓存。主分支依赖和构建规则变化时预热，不计入 PR 验收。缓存不含安装包、签名身份、设备数据库或完整用户目录。运行器镜像滚动更新时，同一标签下的机器可能分配到不同工具版本。此时保留各自的编译缓存，第一次会分别构建。
- **测试失败**　先看发生在编译、启动还是断言阶段。修复后推送，或在确定是环境故障后重跑失败作业。iOS 模拟器只在创建和启动阶段自动重试一次。跨作业重跑可恢复编译缓存，仍需重新生成临时测试产物。
- **结果不可信**　选择重新运行所有作业以强制执行候选所需的全部检查，包括 GitHub 模拟器。相同输入仍可命中编译缓存。无法确认先前结果时重新执行。汇总时发现证据变化或超期会阻断通过。
- **iOS 等待**　优先查看同一提交的 Apple UI 测试。独立工作流可手动测试共享代码。没有适用的 Apple 结果时由 GitHub 执行，详见 [iPhone 构建和排错](ios.md#构建和排错)。
