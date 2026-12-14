# MVP 早期验收记录

> 历史实测。浏览器交付已在 [#19](https://github.com/Foolyou/melody/issues/19) 停用。此页保留旧版本和当时的操作证据，当前安装与测试请使用[原生 iOS 入口](ios.md)。

安全架构变更后的六项场景、设备签名、中继、密钥恢复与当前缺口见[加密与跨端验收](security-verification.md)。以下结果只对应下文标注的早期提交。

2026 年 12 月 14 日，开发分支 `codex/melody-mvp`。对应[总览 #3](https://github.com/Foolyou/melody/issues/3) 和 [MVP 需求基准 a7e4c94](https://github.com/Foolyou/melody/wiki/MVP-需求基准/a7e4c94c2c000296510a6d4d7cba13b19d5dece4)。各项注明实际受测版本。合入情况以 PR 为准。

**跨端工作在 Android 真机通过，iPhone 真机待验。** 由 Melody 发起的工作支持跨端操作。Codex 桌面直接创建的会话在网页中支持选取、查阅和手动更新只读快照。首版仍有单一入口，Server 不可达期间无法从手机下达新任务。

## 验证环境

- Windows 11，Node.js 24.22.1，Git 2.56.1，Codex CLI 0.177.4，Codex 桌面 26.1209.5187.0。
- Omarchy Linux 真机，Node.js 26.12.0，Git 2.56.0，Codex CLI 0.177.4。另用两个 Bubblewrap 0.13.1 无特权容器运行独立 Manager，分别持有测试目录和登记身份。
- Playwright 1.66.0，桌面 Chromium 1370 × 830，移动 Chromium 360 × 740，移动 WebKit 393 × 852。Chrome 真机另行验收。
- 仅使用专用测试目录、虚构项目和临时授权。真实 Codex 调用使用执行端已有的登录。以下仅记录可复核的结果，省略设备标识、连接信息、配对码、凭据、原始日志和对话标识。

### 自动化入口

从 [edca738](https://github.com/Foolyou/melody/tree/edca7380bc22364eb8fc8f9191f74ee845cfad50) 全新导出，在两台主机分别执行 `npm ci --ignore-scripts`、`npm run audit:privacy`、`npm run format:check` 和 `npm test`。Windows 另执行 `npm run test:web`。浏览器安装步骤见 [README](../README.md#开发与检查)。

| 检查 | 预期和结果 |
| --- | --- |
| Windows 服务 | 33 项通过，包括 Windows 专用的初始化进程回收。 |
| Linux 服务 | 32 项通过，Windows 专用测试只在对应平台注册。 |
| 浏览器 | 每种配置运行 7 个场景，21 项通过。检验了触控、长指令换行、窄屏溢出、会话设置、同时待办、跨端决策、断线草稿、切换空间失败时的配对范围，以及重新连接后的版本补做。 |
| 正常命令行 | 在 [edca738](https://github.com/Foolyou/melody/tree/edca738) 的 Windows 交互终端运行 `npm start`、`npm run pair` 和 `npm stop`。终端指纹与 HTTPS 证书一致。未登录返回 401，管理端配对成功，复用同一码返回 403。缺少 Codex 时仍能管理设备。停止后端口关闭。 |

[自动化服务用例](../tests)以受控 Runtime 复现竞态和故障。[浏览器套件](../e2e/workspace.spec.ts)使用临时证书。CI 的[检查流程](../.github/workflows/checks.yml)不依赖真实模型账号或私人设备。[同版本 GitHub Actions](https://github.com/Foolyou/melody/actions/runs/49153595126) 的 Windows 和 Ubuntu 检查均通过。

### 故障复现和修复

- [首次托管检查](https://github.com/Foolyou/melody/actions/runs/49151082424)的 Windows 用例中，三个版本检查全部受阻。将本机临时目录指向同一目录的 Windows 短文件名后复现。Git 返回长路径，原先的目录比较将二者视为不同。改用系统物理路径后，[托管 Windows 复测通过](https://github.com/Foolyou/melody/actions/runs/49151758710)，本机长短路径均通过。[同一用例](../tests/dispatch.test.ts)验证仓库子目录仍被拒绝。
- 在切换空间时让目标空间的状态读取返回 503。修复前仍显示原空间，但配对请求指向目标空间。在 [0761c66](https://github.com/Foolyou/melody/tree/0761c66) 将操作绑定到已显示的空间，失败后回到原会话。三个浏览器配置均用签发的配对码接入新浏览器，核实实际权限属于原空间。
- 项目 Bot 的承载设备离线时，早期版本会阻止其他设备执行独立 Git 核对。在 [edca738](https://github.com/Foolyou/melody/tree/edca738) 保留承载设备授权检查，只放开其在线条件对其他独立验证的限制。普通对话不能转移承载设备。恢复后先聊一轮再补做，成功步骤的标识和更新时间均未变，同一会话有其他任务运行时禁止补做。

## 从电脑到手机，再回到电脑

覆盖 [#7](https://github.com/Foolyou/melody/issues/7)、[#8](https://github.com/Foolyou/melody/issues/8)、[#13](https://github.com/Foolyou/melody/issues/13)、[#14](https://github.com/Foolyou/melody/issues/14)。

### Android 真机

实现版本 [edca738](https://github.com/Foolyou/melody/tree/edca738)。Windows 上运行 Server 与 Manager，电脑 Chromium、Android 16 Chrome 158 在同一局域网直连 HTTPS 入口。USB 用于浏览器自动化，验收流量走局域网。使用专用浏览器标签和临时测试证书，单独核对 TLS 证书信任流程。

1. 在电脑管理端确认测试 Node，允许模型调用，创建一个 Codex 会话。为手机签发浏览器配对码，手机进入同一工作空间。
2. 电脑要求生成一份较长的虚构维护计划。手机从会话列表进入原任务，在「补充要求」中改为仅回复指定标记。原轮次返回 `ORCHID-42`，未新建任务。
3. 下一轮只请求在测试目录执行 `node -p "211+9"`。手机核对命令后批准本次。电脑看到同一个会话中的用户决定和一条退出码 0 的执行记录，返回值为 220。再用一轮相同请求选择拒绝，运行时报告未执行，没有重试。
4. 电脑启动另一项只输出文字的长任务，手机点「中止」。电脑在收到 Runtime 确认后显示「已中止」。四轮工作在同一会话中完成。电脑上展开两次「查看命令」，与手机批准或拒绝的原命令逐字相同。页面可用宽度和滚动宽度都是 390 CSS 像素。
5. 另用受控 Runtime 同时产生输入和审批请求。手机从「待处理」回答问题，两端看到相同结果。另一项目的待处理项不受影响。重复处理返回 409。切换 Space 后未读和待办各自独立。

### iPhone 真机

**尚未通过真机验收。** USB 已识别 iOS 27.2.1 的设备。Safari 调试连接返回 `WebInspectorNotEnabledError`。未改变手机安全设置，未核实页面是否成功载入，也没有完成真机配对或介入。移动 WebKit 自动化只覆盖相应的浏览器布局和流程。

复核时请在同一局域网用 Safari 打开 Server，核验证书并配对，按 Android 步骤重复，额外核对软键盘弹出和前后台切换后的连接、滚动和输入。手工操作无需打开调试权限。自动化调试须先在设备上按 [WebKit 的说明](https://webkit.org/web-inspector/enabling-web-inspector/)启用网页检查器。

### 原生会话

[Codex 桌面接入能力表](desktop-codex.md)记录按目录发现、导入、原标识恢复、运行窗口内介入和回到桌面的分项结果。原桌面进程仍持有写入权时，独立进程的恢复、追加和中止失败。桌面等待输入时只能读到历史问题。写入权释放后，在独立的协议实验中恢复同一对话，完成新轮次的追加、命令批准与拒绝、中止，再交回桌面。共核对九轮记录。另一个进程不能代为审批。对桌面进程直接发起的命令审批未作验证。由于恢复可能自动执行队列，网页保留只读。

### 单次修改权限

在 Linux 和 Windows 真机上使用 [edca738](https://github.com/Foolyou/melody/tree/edca738)，各用空目录分别运行三次。要求 Codex 只通过内置补丁工具新增一份带指定文字的测试文档。默认只读时没有生成文件。开启 `--write` 后，用第二个浏览器身份批准，只生成指定文件，内容一致。选择拒绝时目录保持为空。两次决定和工具结果能在原会话核对。

Windows 的可写沙箱在空目录中自动准备了空的 `.git`、`.codex`、`.agents` 目录。首次测试因目录非空主动拒绝确认。复核这三项均为空目录且不含链接后，仅从测试计数中排除它们，再次核对目标名、内容和目录其余条目。

早期边界试验选择了过大的 Windows 拒读范围，触发原生权限长时间刷新，导致准备会话超时。随后使用 Codex 内置只读配置完成刷新，再次检查成功。已禁止以磁盘根、用户主目录或其上级作为项目或限制目标。复测三种模式的会话准备各约一秒。所有实测结束后再次运行原生只读检查，确认没有遗留测试辅助进程或用户主目录拒读记录。

较早实现会拒绝所有补丁审批，导致启用写入仍不能完成工作。修正后，审批只含操作和项目相对路径。内置补丁涉及越界、敏感路径、链接、删除、移动、长期授权或审批前清单变更时拒绝。[协议用例](../tests/codex.test.ts)另外检查错误轮次、网络和目录扩权、重复审批、取消准备及敏感分片。

## 项目连续性与主 Bot

对应 [#9](https://github.com/Foolyou/melody/issues/9)、[#10](https://github.com/Foolyou/melody/issues/10)、[#11](https://github.com/Foolyou/melody/issues/11) 和 [Bot 与会话](https://github.com/Foolyou/melody/wiki/Bot-与会话/1cb03ffbc50cd1ec76af327d3ad4fb4cdee0a144)。

在 [edca738](https://github.com/Foolyou/melody/tree/edca738) 使用同一 Windows Manager 和已登录的真实 Codex，登记三个独立项目目录。

1. 两个项目分别记住 `FERN-72`、`LIME-19`，同时询问本项目代号。回答分别命中本项目，均未出现另一个项目的代号。结束第一项会话并重启 Manager 和 Server。第一项开新会话，第二项继续原会话。设备身份未变，两个回答仍各自正确。再结束第二项并新建会话，仍只返回第二个项目的代号。
2. 将第三个 Bot 设为空间主 Bot，只允许与前两个 Bot 协作。在原对话选择「自主调度」，要求两个项目分别报告代号。核对计划中的接收方并确认。创建两个独立执行会话，原对话汇总两项结果，可进入原记录。
3. 另让项目 Bot 将一个目标拆为三步。先并行计算 31 + 6 和 21 + 4，再求两者之和。观察到两个子任务同时执行，第三个等待两项依赖。从一个子会话追加要求。三步完成，补充要求留在原轮次，汇总含结果 62。
4. [会话回归](../tests/service.test.ts)覆盖无匹配、唯一匹配、歧义和手动关联，切换主会话保留原工作，旧页面清除已变更的主会话返回 409。[调度回归](../tests/dispatch.test.ts)覆盖越权委派、固定设备、常用环境、未知能力、过期状态、跨设备拼接条件和依赖循环。

## 多设备、离线与恢复

对应 [#4](https://github.com/Foolyou/melody/issues/4)、[#6](https://github.com/Foolyou/melody/issues/6)、[#12](https://github.com/Foolyou/melody/issues/12)、[#15](https://github.com/Foolyou/melody/issues/15) 和 [Capability 与设备](https://github.com/Foolyou/melody/wiki/Capability-与设备/1cb03ffbc50cd1ec76af327d3ad4fb4cdee0a144)。

目标提交为 [edca7380bc22364eb8fc8f9191f74ee845cfad50](https://github.com/Foolyou/melody/tree/edca7380bc22364eb8fc8f9191f74ee845cfad50)。在 Windows 启动 Server 及本机 Manager。按[部署步骤](operations.md)让 Linux 与两个隔离容器分别配对、确认。两台真机检测到 Node.js、Git 和可用 Codex，两个容器没有 Codex，仍可以核对版本。

1. 指定 Linux 执行只回复合成标记的真实 Codex 任务。看到执行中后关闭 Windows Server 15 秒，同时核实入口不可访问。只重启 Server。Linux 重连后，同一任务只出现一次助手答复，任务总数仍为 1。
2. 用只含目标项目提交历史的 Git bundle 准备两个真机工作副本。容器 A 使用另一个测试提交，容器 B 准备同一版本后暂停其 Manager。将该离线设备指定为本次项目 Bot 的承载设备。向项目 Bot 的「跨设备版本验证」提交完整哈希并选择四台设备。
3. 在原对话核对通过、未通过和未执行，打开各步骤的验证记录。再让容器 B 用原状态目录重连，只补做未执行步骤，最后撤销一项设备授权重试。

| 执行环境 | 实际结果 |
| --- | --- |
| Windows 与 Linux | 两台均通过 Git 对象连通性与差异检查，每台 2 项，清单各含 64 个文件。 |
| 容器 A | 已执行，当前提交与目标不一致，显示未通过。 |
| 容器 B | 离线时未执行。重连后身份不变，指定版本补做通过，清单与真机一致。先前成功的任务标识与更新时间不变。 |
| 授权收窄 | 对被排除设备再次发起检查返回 403。 |

两台真机与补做成功的容器都得到清单 SHA-256 `f114f7e78f447b7d8e8c65703c5b005ddb05c49ca899d5f7eb93d155b5649b06`。可在对应提交的仓库用下面的命令独立核对。该值是 Git 清单摘要，编译和测试另行执行。

```sh
node -e "const b=require('node:child_process').execFileSync('git',['ls-tree','-rz','--full-tree','edca7380bc22364eb8fc8f9191f74ee845cfad50']);console.log(require('node:crypto').createHash('sha256').update(b).digest('hex'))"
```

### 授权与数据

对应 [#5](https://github.com/Foolyou/melody/issues/5) 和 [Space 与授权](https://github.com/Foolyou/melody/wiki/Space-与授权/1cb03ffbc50cd1ec76af327d3ad4fb4cdee0a144)。以下使用临时状态和受控 Runtime，对比正常与拒绝路径。

| 边界 | 操作与结果 | 用例 |
| --- | --- | --- |
| 浏览器和设备授权 | 在获准 Space 处理工作。换到另一 Space 或撤销访问后直接请求被拒绝。撤销管理端或退出配对后，在 Manager 收到变更时尚未调用模型的请求停止发送。无模型授权时仍可做内置版本检查。 | [服务](../tests/service.test.ts) · [安全](../tests/safety.test.ts) |
| 委派 | 接收方有更多设备时，发起方的限制仍生效。禁止跨 Space 查询和委派。开启严格隔离后因无法证明底层隔离而阻止新工作。 | [调度](../tests/dispatch.test.ts) |
| 目标离线 | 从第二个浏览器读取早期历史，再暂存新要求。恢复后保留早期和最近消息，收到确认后清空暂存请求，撤销期间的工作不再执行。 | [服务](../tests/service.test.ts) |
| 确认丢失与重连 | 在接收确认、批准和完成后分别断开。重复投递仍只有一次执行和一次决定。Manager 重启找不到终态时保持待确认，只核对原条目。 | [重连](../tests/recovery.test.ts) |
| 存储 | 检查 SQLite 文件及日志未含明文样本，篡改或对调密文后读取失败。按会话拆分时模拟事务中断，旧记录完整，正文损坏不影响打开另一会话。 | [历史](../tests/history.test.ts) · [安全](../tests/safety.test.ts) |
| 本地目录 | 服务数据、密钥、能力状态文件通过目录链接落入项目时拒绝启动。第二个进程无法取得同一状态目录的写权限。 | [命令行](../tests/cli.test.ts) |

存储测量使用 Windows 临时数据库、32 个会话，每个 120 条约 3,000 字符的合成消息。对同一组数据分别调用 7 次列表读取、单会话读取、仅改进度并保存，取中位数。整份空间存储的 [e13140a](https://github.com/Foolyou/melody/tree/e13140a) 分别为 78.1、72.9、155.2 毫秒。拆分正文的 [11fe49a](https://github.com/Foolyou/melody/tree/11fe49a) 分别为 0.3、1.3、1.5 毫秒。测量只覆盖本机存储操作。自动化检查列表不读取正文，进度变化不重写无关聊天。迁移与回退见[部署说明](operations.md#数据存放与恢复)。
