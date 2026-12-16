# Windows 与 Android 候选验收

2026-12-16，候选 [d9d0ab5](https://github.com/Foolyou/melody/tree/d9d0ab593fc5b4ce20fa6f44d0c55b7782bd8e4e) · [PR #40](https://github.com/Foolyou/melody/pull/40) · [首版范围](https://github.com/Foolyou/melody/wiki/首版实施与验收/20ba1ee7b02e0cc17a6eb7684c998fb03c7deb39)

已用两个虚构项目跑通 Windows 发起、Android 介入、Windows 接续。结果可用于试用评审。以下首轮检查使用 Android 模拟器。后续在 [Android 真机与公网连接复验](public-transport.md)中补测 ARM64 应用、公网 QUIC、WSS 回退和自动建连修复。仍未做正式发布签名和完整无障碍验收。

## 运行条件与产物

Windows x64，系统构建 26300，125% 缩放。Android 15，API 35，x86_64 专用模拟器。Rust 1.97.0，NSH 0.9.0，Codex 通过 `codex.exe app-server --stdio` 运行，实测版本 0.178.0-alpha.5。使用独立数据目录、临时身份和测试用 Codex 对话。所有网络路径均未用 ADB 业务端口转发。

| 本地候选产物 | 验证边界 | SHA-256 |
| --- | --- | --- |
| Melody-0.1.0-windows-x64.exe | 当前用户安装、升级、卸载、重装，未做发布签名 | `c99f2f2dcd40e757989bf6569d0ae0182b8badf71290145392b1ac94df60b415` |
| Melody-CLI-0.1.0-windows-x64.zip | 归档内 CLI 与安装源一致，含 Server 和 Manager | `7f5d569a03fa06a455b365e5560cad6af81d2fb9e57d0052ed4d6fed9ea4760f` |
| Melody-android-x86_64-test.apk | 测试签名 v2/v3，升级、实际运行并回读安装包摘要 | `0e6da14d7971805010b66913cfa804c5895a526952a88c077f7c462a241daa92` |
| Melody-android-arm64-v8a-test.apk | 测试签名 v2/v3，后续在 Android 16 ARM64 真机运行并核对安装摘要 | `7d932e132c5597f5b2b562b6a2bb04ef6f6a46764d28ea72921cae391a89dcd1` |

文件摘要标识本轮产物。时间戳和测试签名会影响其他构建的摘要。Linux x86_64 只承载临时无界面 Server 和隔离测试，未交付桌面或 Manager。

## 按阶段复核

| 阶段与范围 | 实际检查与结果 |
| --- | --- |
| M0 / [#32](https://github.com/Foolyou/melody/issues/32) [#38](https://github.com/Foolyou/melody/issues/38#issuecomment-7755976130) [#39](https://github.com/Foolyou/melody/issues/39#issuecomment-7756301232) | 两端使用同一 Rust 客户端 SDK。Windows 实际窗口独立调宽、收起与展开、中文草稿、跨窗移动、共享锁、退出和重开。副窗口约 530 个逻辑像素时只隐藏自己的侧栏。NSH 引擎另测分屏、拖动、键盘、流式选区与复制、浅深色对比度。Android 使用 TalkBack 和焦点观察器检查移动路径，约 332 dp、140% 字号下批准与拒绝均在屏内。 |
| M1 / [#4](https://github.com/Foolyou/melody/issues/4#issuecomment-7756108305) [#37](https://github.com/Foolyou/melody/issues/37#issuecomment-7755952225) | 同机运行两套独立命名的 Server 和 Manager。终止一台 Manager 后约 559 ms 恢复，另一实例进程不变，显式停服保持停止。任务排队后强制结束 GUI，任务仍完成。服务运行时拒绝覆盖安装和卸载。停服后升级保留数据和自启选择，卸载移除自启与程序并保留加密数据。CLI 独立解锁，短期监控只读状态和期限，过期、撤销及重启后拒绝。 |
| M1 / [#5](https://github.com/Foolyou/melody/issues/5) [#33](https://github.com/Foolyou/melody/issues/33#issuecomment-7756279668) [#35](https://github.com/Foolyou/melody/issues/35) [#36](https://github.com/Foolyou/melody/issues/36) | [跨端加入](../crates/engine/tests/cross_device.rs)、[权限与竞态](../crates/domain/tests/authority.rs)、[恶意转发](../crates/engine/tests/untrusted.rs)、[恢复](../crates/engine/tests/recovery.rs)。独立终端验证自动加密备份、恢复卡、向可信 Manager 核对、轮换和旧设备拒绝。无法确认最新状态时不放行。 |
| M2 / [#7](https://github.com/Foolyou/melody/issues/7) [#8](https://github.com/Foolyou/melody/issues/8#issuecomment-7746318568) [#13](https://github.com/Foolyou/melody/issues/13#issuecomment-7756042110) [#14](https://github.com/Foolyou/melody/issues/14) | 用真实 Codex 在两个项目并行工作，核对原会话追问、追加、竞争审批、拒绝和实际中止。另在专用桌面对话读取两轮记录，重复关联只生成一项，拒绝错项目和错版本。该对话复测前已归档，第一次查询为零，按合成标记和原目录核对后临时恢复，测毕已重新归档。另一个运行时正在执行的桌面回合未证实能接管。 |
| M3 / [#6](https://github.com/Foolyou/melody/issues/6) [#9](https://github.com/Foolyou/melody/issues/9) [#10](https://github.com/Foolyou/melody/issues/10) [#11](https://github.com/Foolyou/melody/issues/11) [#12](https://github.com/Foolyou/melody/issues/12) | [项目委派](../crates/engine/tests/workflow/delegation.rs)在另一端确认计划，两项并行工作完成后第三项消费前两项结果。重开后身份、决定和主会话保持。另用[两个 Windows 进程](../crates/cli/tests/managers.rs)验证固定版本、能力约束、失败、离线和只补缺项。Linux 用户、进程与挂载命名空间仅验证节点登记、断开和重连。 |
| M4 / [#15](https://github.com/Foolyou/melody/issues/15) [#26](https://github.com/Foolyou/melody/issues/26) [#34](https://github.com/Foolyou/melody/issues/34#issuecomment-7755987764) | 复测真实网络、安装包、故障恢复、历史和离线投递。历史测试样本首次加密响应 4,489,518 字节，追加一条消息后增量 4,765 字节。Windows 本地工作区标准测试 72 个通过，另行运行 9 个默认忽略的用例，按测试名去重共 81 个。另有 Linux 隔离节点用例 1 个、CI 范围测试 5 个。 |

## 配对与连续工作

局域网在模拟器里手工填写邀请。公网用内存里的临时二维码，经虚拟相机读取，手工提交申请。两次都核对回到前台后输入仍在，且无障碍树不包含邀请码明文。在 Windows 核对设备指纹并给测试设备设定短期权限。

1. Windows 同时发起两个项目。甲申请在允许的目录内追加一行约定标记，等待时目标文件不存在。乙在甲等待期间已独立完成。
2. 从 Android 收件箱核对来源、命令与目录。甲批准一次，手机追问上一轮的标记，收到原线程的正确回答。另一次拒绝后文件行数不变。手机中止乙后按执行端记录核对为已停止。
3. 另做两次故障注入。临时测试进程包装同版 `Station::service`，在决定已持久化、响应进入转发队列前暂停。模拟器失去默认网络后丢弃响应。批准和拒绝各一次，离线列表显示待核对，不能重复决定。该断点仅用于试验，未编入分发程序。
4. 恢复原版 Manager，从 Windows 原会话核对甲共两次批准、两次拒绝、两条命令完成记录，测试文件正好两行。乙有独立答复和中止记录。此结果仅对应已检查的操作。对外部副作用不明的请求，不能凭超时推定失败并重新执行。
5. 局域网另测两端同时输入，Windows 仍保留自己的中文草稿。手机明确选择追加后才合并。另一端推进轮次后，两端都提示重新选择发送目标，未自动发送旧稿。

## 响应时间

首次请求包含建立通道和鉴权。热查询复用连接。单位为毫秒，表内为 P50 / P95。公网试验与局域网试验分开运行，模拟器和工作站共用一个物理网络出口。

| 路径 | 首次已鉴权请求，20 次 | 查询回执，100 次 |
| --- | --- | --- |
| Windows 本机 IPC | 2.55 / 4.12 | 0.146 / 0.272 |
| 宿主私网适配器直连 QUIC | 16.92 / 18.03 | 1.29 / 1.70 |
| 私网强制经 Server 的 QUIC | 16.79 / 19.64 | 1.84 / 2.46 |
| 私网强制经 Server 的 WSS | 109.33 / 276.68 | 1.98 / 2.90 |
| 公网自动选路，实际 WSS | 301.00 / 344.64 | 17.23 / 23.02 |
| 公网指定 WSS | 91.08 / 318.16 | 18.88 / 26.30 |

公网自动模式只到 Server 的空载探测为 9.10 / 15.91 ms。完整回执另经过执行端，二者样本不配对，无法从两个分位数相减得出额外 CPU 开销。主动阻塞 3.2 秒的私网转发试验每种路径 20 次，QUIC 和 WSS 恢复 P95 分别为 927 和 1180 ms。

| Android 前台与网络恢复，公网 WSS，每项 30 次 | P50 | P95 | 最长 |
| --- | --- | --- | --- |
| 短暂切出后回到已连接界面 | 154 | 179 | 217 |
| 默认网络消失至显示离线 | 220 | 276 | 299 |
| 重新启用虚拟 Wi-Fi 至系统有默认网络 | 3982 | 4034 | 4042 |
| 系统有默认网络至应用恢复连接 | 580 | 866 | 872 |
| 重新启用虚拟 Wi-Fi 至应用恢复连接 | 4569 | 4841 | 4842 |

短时切换不含人工解锁。Windows 优化构建下，NSH 引擎以 24 MiB 合成历史连续测五次，每次 399 个输入间隔。可见更新间隔 P95 为 32.00–32.30 ms，单次最长 47.34 ms。这个测量截止到引擎可见更新，未测显示器扫描输出。

## 复核入口

- [工作流](../.github/workflows/verify.yml)固定平台和依赖检查。[候选运行](https://github.com/Foolyou/melody/actions/runs/49692889042)只覆盖自动化部分。构建本机加密依赖后运行 `cargo test --workspace --locked`、`cargo fmt --all -- --check` 和 `node --test ci/scope.test.mjs`。Windows 服务安装检查见 [install-test.ps1](../ci/install-test.ps1)。
- [原生线程](../crates/engine/tests/runtime.rs)、[工作流](../crates/engine/tests/workflow.rs)和[隔离实例](../crates/cli/tests/managers.rs)的实机专用用例需单独选中。先阅读各自的前提，只允许用指定虚构项目。禁止对用户项目或私人对话批量运行忽略项。
- [延迟测试](../crates/engine/tests/latency.rs)使用优化构建。[模拟器脚本](../scripts/test-emulator-latency.ps1)会核实虚拟设备序列号和 AVD 名称，分别运行私网适配器和临时外部 Server 场景。[长记录刷新](../apps/melody/src/bus/stream.rs)单独执行，记录历史大小和间隔。

## 安全检查与限制

- [更换 Server 身份](https://github.com/Foolyou/melody/issues/33#issuecomment-7756279668)时保持测试地址和端口不变。Android 拒绝新身份，手动重连仍失败。用原接入文件分别做自动、QUIC、WSS 探测，均返回 `untrusted`。恢复原身份并明确重连后，收到新任务的结果。另测有合法传输身份的 Server 篡改、替换及重放。服务仍可使链路不可用或观察流量特征。
- Windows 在系统桌面未锁定的情况下，操作后空闲约 15 分钟。两个窗口都切换至解锁界面，未显示测试项目、操作结果或其他设备的草稿。独立查询 Manager 仍在运行。
- 同一 Android 进程在后台停留 306 秒后回到锁屏。解锁恢复草稿。强制终止测试进程再启动后验证进程已更换，解锁后草稿仍在。熄屏唤醒后再次锁定。撤销设备后重开只显示加入工作站入口。
- Windows 和 Android 在打开的库及写入日志中未找到合成消息、草稿和审批标记。Android 解锁时扫描 6 个私有文件，其中 1 个写入日志，锁定时扫描 4 个文件。另查该进程当次可用的 392 行日志。Windows 局域网模式的 16 个文件中命中了 Server 数据库及其写入日志的 SQLite 文件头。Server 有投递索引，未查到合成业务正文。该抽查不涵盖系统内存、第三方输入法、外部工具自行保存的记录或终端失陷。
- [Android 包检查](../scripts/check-android.ps1)覆盖权限和备份排除配置。它不能证明所有厂商的迁移工具都遵守这些配置。
- 在独立安装目录验证当前用户安装和自启配置，未重启宿主系统，未用第二个 Windows 账号验证权限隔离。只使用一台显示器，未验证跨实体显示器移动、Windows 读屏软件逐项朗读或完整无障碍合规。
- 公网使用独立测试端口，未改已有网站。首轮只跑通 WSS。后续另用允许 UDP 的临时入口[跑通公网 QUIC](public-transport.md)。未测生产标准端口及公网 P2P。真实蜂窝、实体相机和厂商特定后台限制留待相应设备复验。
- 结果不代表独立安全审计或对外部程序执行次数的普遍保证。新增实例的回退方式是停用对应的 Manager 和 Server，保留加密数据与离线恢复材料，在独立数据目录核验旧版。未验证跨版本数据降级，不要让旧版写入唯一副本。
