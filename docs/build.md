# 构建与复测

[验收规则](https://github.com/Foolyou/melody/wiki/验证与交付流程) · [工作流](../.github/workflows/verify.yml) · [当前开发范围](https://github.com/Foolyou/melody/wiki/MVP-需求基准#当前开发范围)

## 快速反馈

在仓库根目录暂存这次的改动后执行。工具不会提交、推送、装包或切换设备。

```powershell
node ci/quick.mjs
node ci/quick.mjs --app
```

两条命令选一条。第二条额外运行 Windows 客户端的离线测试。首次使用先用 `./scripts/test-windows.ps1 -Mode Test -Package melody-app` 准备依赖，后续在同一工作树增量编译。需要实际打开应用时用下方开发版构建入口。

新建的 Windows 工作树可以运行 `node ci/quick.mjs --app --seed`。首次准备会把主工作树的第三方调试依赖和原生库复制到本地独立的 `target` 目录，再让 Cargo 检查输入并重编 Melody。只有在**确认主工作树及其构建目录可信**时才使用。主工作树需位于本地的 `origin/main` 提交、已完成客户端测试，两个工作树的依赖清单、锁文件、工具链和原生库编译脚本须一致。保留几 GB 可用空间。已有 `target`、自定义 Cargo 输出目录或 CI 环境不使用此选项。之后复测去掉 `--seed`。跨工作树不复制 Release、增量目录、应用程序或工作区 crate 的指纹。

默认比较 `origin/main` 与 HEAD 的共同祖先和当前暂存树。可在命令末尾追加基线提交，例如 `node ci/quick.mjs --app HEAD_SHA` 中把 `HEAD_SHA` 换为实际提交的十六进制前缀。工作区有未暂存或未跟踪文件时先整理，工具会在开始和结束时检查。使用 Git 和 Node.js 并行检查补丁、隐私、范围与证据规则。出错时按输出中的检查名运行对应单项查看详情。快速反馈无需 WSL、Python 或 Apple 工具链。候选验证和发布另行验收。

## 本地开发

### Windows 桌面与命令行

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

开发版程序位于 `target/debug/`，安装包生成入口使用独立的 Release 配置。指定单个包时先核对其依赖，仅在需要时准备原生 OpenSSL。连续执行时使用相同的包选择、工具链和目标目录。Cargo 会检查输入变化，必要时重编译。依赖齐备后可加 `-Offline` 限制 Cargo 联网。Windows 打包使用 Inno Setup 7.1.1，可通过 `-Compiler` 指定 ISCC。候选验收会用 SHA-256 将 ZIP 中的 CLI 和安装后的两个程序与本次编译结果逐一比对。安装、升级和卸载测试只在一次性 Windows 环境执行。

`-Parallel` 只用于完整工作区。首次运行会下载并校验 [cargo-nextest 0.9.154](https://github.com/nextest-rs/nextest/releases/tag/cargo-nextest-0.9.154) 的 Windows x64 压缩包和程序，保存在项目的 `target/tools/`。以后使用已核验的程序，可加 `-Offline`。并行上限为四项，失败不自动重试。[文档测试](https://nexte.st/docs/running/)另用 `cargo test --workspace --locked --doc` 执行。普通 Cargo 模式和单包测试无需下载 nextest。

### Linux 命令行与无界面服务

从仓库根目录执行。默认 CLI 包含 Manager，独立 Server 使用关闭默认功能的构建。两种构建会输出同名程序。

~~~sh
cargo test --locked -p melody --test interface
cargo test --locked -p melody-engine --lib
cargo test --locked --no-default-features -p melody -p melody-domain -p melody-security -p melody-transport
cargo build --locked --no-default-features -p melody
~~~

Linux 只选择上述包。GUI 的交互、编译和安装均在 Windows 验证。Android、iOS 和 Linux GUI 已暂停开发和测试。无需连接台架设备或启动模拟器。

## 从草稿到合入

1. 按[协作规约](../AGENTS.md)暂存、扫描和检查范围。草稿 PR 每次推送都会检查范围、隐私和补丁。涉及共享代码时还会编译和测试核心契约。
2. 草稿的 **Draft feedback** 仅用于开发。转为待评审后查看 **Scope and privacy** 中的完整候选范围、复用作业链接和到期时间。后续推送仍按整个 PR 判断。文档改动不会覆盖此前改动所需的验证。
3. 合入前确认当前基线和最新提交的 **Verification** 通过，核对 Linux CLI、共享核心、Windows 工作区和安装验收。对有包含关系的 PR 用 `git merge-base --is-ancestor` 核对提交和目标，逐项保留验收证据，仅对覆盖全部改动的最终候选运行完整验证。按 PR 模板记录耗时、复用来源和未覆盖项。

草稿、候选、主分支预热各自核对运行类型。预热只准备 Linux 和 Windows 依赖，不作为 PR 验收证据。移动端独立工程和打包脚本只执行补丁、隐私和范围检查。共享代码和未知输入仍需通过全部活动平台检查。

复用限同仓库、同一 PR、同一基线下的祖先提交。每项检查对比完整输入，包括路径、文件内容、权限和相关构建配置。原作业和对应汇总都要成功，期限从来源运行创建时起算六小时。后续提交只能引用实际执行的作业，不能靠反复提交文档延长期限。编译缓存命中只省去部分编译时间，未取得合格结果的检查仍需运行。

### 排错

- **缺包或编译失败**　检查对应作业的工具链和缓存命中记录。Windows 原生库与 Cargo 中间文件分开缓存。本工作流仅对同仓库的分支启用缓存。主分支的依赖和缓存输入变化时按需预热 Linux 和 Windows。预热不计入 PR 验收。缓存不含安装包、签名身份、设备数据库或完整用户目录。运行器镜像滚动更新时，同一标签下的机器可能分配到不同工具版本。此时保留各自的编译缓存，第一次会分别构建。
- **测试失败**　先看发生在编译、启动还是断言阶段。修复后推送，或在确定是环境故障后重跑失败作业。跨作业重跑可恢复编译缓存，仍需重新生成临时测试产物。
- **结果不可信**　选择重新运行所有作业以强制执行候选所需的全部检查。相同输入仍可命中编译缓存。无法确认先前结果时重新执行。汇总时发现证据变化或超期会阻断通过。
