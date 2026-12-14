# 加密与跨端验收

> 历史实测。浏览器交付已在 [#19](https://github.com/Foolyou/melody/issues/19) 停用。此页保留旧版本和当时的操作证据，当前安装与测试请使用[原生 iOS 入口](ios.md)。

> 本页保留 162a220 及更早版本的实测记录。后续版本已更换中继协议、配对流程和审计方式。当前操作见[密钥、中继与恢复](security.md)，新增实测见[中继安全验收](relay-verification.md)。

2026 年 12 月 14 日。对应 [#18](https://github.com/Foolyou/melody/issues/18)、[安全与信任边界](https://github.com/Foolyou/melody/wiki/安全与信任边界/f03652e7e69ac0799bde7fba12ee20ea01c369fa) 和 [MVP 版本验收](https://github.com/Foolyou/melody/wiki/MVP-需求基准/f03652e7e69ac0799bde7fba12ee20ea01c369fa#版本验收)。本页记录 [PR #17](https://github.com/Foolyou/melody/pull/17) 开发分支的结果，合入状态以 PR 为准。[旧版验收](verification.md)保留桌面接管、文件审批与早期性能对照。

**Android 真机已完成跨端工作。iPhone 真机未验。** 在 Melody 发起的工作可从手机介入。现有 Codex 桌面会话只支持按授权选取和手动更新。协调端能解密工作内容，必须由用户控制。所有中继试验均在隔离环境进行。

## 版本和复现范围

- [162a220](https://github.com/Foolyou/melody/tree/162a220) 是本轮验收的应用版本。各次真机实验分别标注提交。只用独立测试目录、合成项目和临时设备身份。真实 Codex 试验使用执行端已有登录，结束后归档测试对话。
- Windows 11、Node.js 24.22.1、Codex CLI 0.177.4。Omarchy Linux 真机、Node.js 26.12.0、Codex CLI 0.177.4，另用 Bubblewrap 0.13.1 运行两个无特权 Manager。Android 16、Chrome 158，390 × 727 CSS 像素。
- Windows 用全新检出，按[开发与检查](../README.md#开发与检查)执行安装、格式检查和 `npm run verify`。隐私扫描、类型检查及构建通过，49 项服务测试和 33 项浏览器测试通过。Playwright 覆盖桌面 Chromium、移动 Chromium 与移动 WebKit，各 11 项。依赖审计当次报告已知漏洞 0 项。
- Linux 对同一提交的源码归档核对 SHA-256，按锁文件重新安装依赖，执行 `npm run format:check` 和 `npm test`。46 项服务测试通过。两个系统的文件权限与进程回收用例按平台注册。自动化套件使用受控 Runtime，真实模型调用另列。
- [持续集成](../.github/workflows/checks.yml)分别在 Windows 和 Ubuntu 安装依赖、检查隐私和格式、构建并测试。Windows 运行桌面浏览器，Ubuntu 运行三种浏览器配置。最新提交的运行链接在 PR。

## 六项场景

| 场景 | 操作与预期 | 观察结果 |
| --- | --- | --- |
| 多项目管理 | [d9cc507](https://github.com/Foolyou/melody/tree/d9cc507) 通过隔离中继让两个项目分别记住不同的决定。重启协调端和 Manager 后，一个项目新开会话，另一个继续原会话。 | 真实 Codex 分别返回本项目标记 `PEONY-54` 与 `MINT-83`，没有混用。 |
| 跨端连续工作 | [ff9c86c](https://github.com/Foolyou/melody/tree/ff9c86c) 电脑发起，Android 经中继补充、批准、拒绝、中止，回电脑核对。 | 同一会话四轮。批准的计算执行一次，拒绝未执行，中止获运行时确认。iPhone 未完成。 |
| 主 Bot 统一调度 | [d9cc507](https://github.com/Foolyou/melody/tree/d9cc507) 主 Bot 请求两个项目报告决定，确认前后对照步骤、目标和结果。 | 确认前没有执行子任务，确认后两个项目分别返回，原会话汇总两项，可进入对应子会话。 |
| 自主调度 | 同版本由项目 Bot 拆为两步并行计算、第三步汇总。执行中进入一个子会话补充要求。 | 补充送达原步骤。前两步得到 37 和 25，后续步骤等待两项完成，汇总为 62。 |
| 跨设备协作 | [ff9c86c](https://github.com/Foolyou/melody/tree/ff9c86c) 在 Windows、Linux 和两个模拟 Node 指定同一提交。一个模拟设备检出不同版本，另一个承载 Bot 且离线。 | 两台真机各完成两项 Git 核对，87 个文件摘要相同。模拟设备分别报告版本不符和离线。恢复原设备后只补做缺失项，成功记录及时间不变。移出授权范围后请求返回 403。 |
| 隔离与恢复 | 同版本在 Linux 真实任务运行时停协调端 15 秒。另用[故障注入](../tests/recovery.test.ts)丢弃确认、重投启动和结果、替换目标并跨空间尝试。 | 停机期间入口不可达。重连后原任务只有一条预期答复，测试对话已归档。重复投递未重复执行，替换目标和跨空间操作被拒。 |

两台真机的 Git 文件清单 SHA-256 为 `d8bf6aae97214d9ea270eda7b89316b8145ac60dcff2d1257b1391b04b24519b`。该值对应 `ff9c86c`。此后[进一步限制 Windows 新建目录的访问](https://github.com/Foolyou/melody/compare/ff9c86c...162a220)，未改变 Git 核对逻辑。版本检查不改变检出、不运行仓库脚本。

## 跨端与原生会话

1. 用独立测试证书在可信局域网完成配对，核对手机与管理端指纹，手机切换到单独的中继主机名。中继经 USB 反向转发在手机本地可达。协调端与中继均要求混合密钥协商。自动化只在测试标签页对两个预期来源处理临时证书，未更改系统信任。此试验没有验证公网可达性或证书部署。
2. 在 [f58ba47](https://github.com/Foolyou/melody/tree/f58ba47) 和 [ff9c86c](https://github.com/Foolyou/melody/tree/ff9c86c)，Windows 发起长任务，手机补充要求后同一轮返回 `ORCHID-42`。第二轮核对命令 `node -p "211+9"` 后只批准一次，电脑回看结果 220、退出码 0。第三轮拒绝相同请求，未执行。第四轮在手机确认新任务已显示后中止，电脑收到已中止状态。
3. 在 [ff9c86c](https://github.com/Foolyou/melody/tree/ff9c86c)，Android 真机配合受控 Runtime 复测中继、项目决定、单次审批、返回直连和撤权。一次任务、一次审批，撤权后回到配对页。页面滚动宽度与可用宽度均为 390。该次使用已打开的标签页。桌面 Chromium 和移动 Chromium 自动化另验证缓存界面重开。
4. iPhone 可通过 USB 识别，连接 Safari 检查器返回 `WebInspectorNotEnabledError`。未修改设备设置。配对、证书、存储、中继、审批和中止均待真机验证。移动 WebKit 只能覆盖相应浏览器引擎上的界面与流程。
5. [原生会话实验](desktop-codex.md)说明桌面持有写入权时的限制。在 [23a3e1a](https://github.com/Foolyou/melody/tree/23a3e1a) 用真实 Codex、全新空目录、仅允许原生历史、两段经中继的连接验证查找与刷新。首次等待结果超时，未能确认原因。随后连续六次均复用同一测试内的会话，正确匹配项目，两次读取均无候选。含内容的选取、只读更新、去重和撤权在新版用合成样本跑完三种浏览器配置，未读取私人对话。

## 安全边界与反例

| 核对项 | 入口与结果 |
| --- | --- |
| 连接与身份 | [真实 TLS 握手](../tests/tls.test.ts)读回 `X25519MLKEM768`。TLS 1.2 失败，仅提供 X25519 在兼容模式成功、强制模式失败。[设备签名](../tests/security.test.ts)分别替换两份签名、挑战、方向和序号，校验失败。浏览器签名和 TLS 证书仍为传统算法。 |
| 中继可见内容 | [中继测试](../tests/relay.test.ts)观察转发报文，在业务报文里未检出样本正文、设备、会话、任务或空间的原标识。中继目录仅有其 TLS 文件。错误接入密钥、篡改与重放失败。中继仍能观察路由、时序、来源和大小，也能阻断通信。 |
| Web 发布和切换 | [浏览器测试](../e2e/workspace.spec.ts)在直连配对后阻断直连 API，再经中继发起、批准和查看结果。Chromium 另阻断首页、重开界面，检查缓存无 API 内容。中继请求无 Cookie、授权头或样本明文。撤权后隐藏内容，切回直连要求重新配对。 |
| 授权与执行 | [签名测试](../tests/security.test.ts)验证指纹确认前不可读，错误身份、签名、过期和重放失败。替换审批显示内容返回 409，签署后替换决定返回 403，两者执行次数均为零。原请求经有效决定处理一次。[执行端](../tests/recovery.test.ts)重新核对设备、空间、目标、授权时效及重试。 |
| 配对与调度 | [权限测试](../tests/safety.test.ts)确认普通终端不能预览候选历史或管理其他空间，保存项目决定不会把它们附到历史查找任务。[调度测试](../tests/dispatch.test.ts)核对授权交集、具体目标和依赖。 |
| 密钥和历史 | [恢复测试](../tests/backup.test.ts)导出两个空间，拒绝错误密钥、用途混用、篡改、覆盖已有目录和未知存储版本。恢复后旧身份、审批和队列失效。重新授权 Bot 后新任务可取用原决定，旧会话内容、状态和时间保持不变。 |

在 [162a220](https://github.com/Foolyou/melody/tree/162a220) 用 Windows 实际命令行执行[中继、导出、校验、恢复和换钥](security.md)，重启核对空间与设备身份。在 [d9cc507](https://github.com/Foolyou/melody/tree/d9cc507) 从 [80bae17](https://github.com/Foolyou/melody/tree/80bae17) 的合成数据库同步升级两端，保留证书、设备登记、聊天和项目决定。旧登录不能访问，旧待办没有执行，重新授权后新任务执行一次。

## 发现的问题与复测

- 移动 WebKit 在主机名相同、仅端口不同的隔离测试中曾携带测试 Cookie。中继拒绝该请求。浏览器已禁止同主机名中继，三种配置均验证切换被阻止且无请求发往该地址。
- 早期 Android 实验中有一次中止未获执行端确认。首次触发时无法确定手机是否显示新一轮，未将其计为成功。加入[加密长轮询和经过认证的心跳](https://github.com/Foolyou/melody/commit/f58ba47)后，按原会话和当前任务核对终态。另保留传输层心跳、丢弃 7 帧业务报文，约一分钟后设备显示离线、任务待确认。恢复转发后核对原任务，没有重跑。
- Windows 关闭 Manager 时，未完成的状态探测一度重新启动 Codex。修复[退出时的竞态](https://github.com/Foolyou/melody/commit/dad0313)后，同一复现中遗留的子进程从 1 个降到 0 个。
- [恢复记录](https://github.com/Foolyou/melody/commit/965ee46)曾被日常权限复核改写提示。修复后不参与实时调度。界面只提供查阅和重新授权项目的入口，不提供旧任务的控制入口。
- 首次查找原生历史时，网页曾用创建会话之前的状态签名，请求被拒。改为[一次签名完成创建与查找](https://github.com/Foolyou/melody/commit/23a3e1a)。三种浏览器配置复测通过。匹配变化或权限不足时没有空会话，重复提交没有再次读取。
- [Ubuntu 移动 WebKit 一次超时](https://github.com/Foolyou/melody/actions/runs/49188518275)发生在同主机中继测试中。原场景在本机连续 16 次通过，日志不足以确认原因。另用未完成 TLS 握手的预连接复现协调端和中继关闭受阻。[修复](https://github.com/Foolyou/melody/commit/e99e107)后两端均在 2 秒内退出，同一浏览器场景再跑 12 次通过。保留原断言、超时和零重试设置。
- Windows 临时目录曾继承额外的访问授权。首次修复未正确处理旧密钥继承规则，且无效项目配置会留下空目录。现在先校验配置，再创建目录。[文件权限测试](../tests/private-files.test.ts)覆盖创建、旧数据匹配与不匹配、保留拒绝规则、防止覆盖与硬链接。Linux 验证密钥不对组或其他用户开放，放宽到组可读后拒绝使用。
- 进一步验证发现其他程序可能改变父目录权限。在 [162a220](https://github.com/Foolyou/melody/tree/162a220) 为每个新建的私有子目录单独限制继承。在新状态目录用默认只读项目运行真实 Codex，收到一次预期答复。运行后回读协调端、Manager 与密钥目录内 17 个对象的权限，未发现额外授权。

## 仍需注意

本次验证未覆盖公网部署、终端或协调端失陷、外部模型内部处理、所有浏览器的证书与密钥保护，也未完成独立密码学审计。用户须自行保管独立的恢复密钥并核对备份时间。协调端不可达时，新请求无法送达。完整限制和回退方式见[密钥、中继与恢复](security.md)。
