# Melody 协作规约

## 以什么为准

- [Wiki](https://github.com/Foolyou/melody/wiki) 是需求的真值。引用具体页面，需求发生变化时记录对应修订。
- 代码是实现现状的真值。描述现状时指明版本，区分已合入的行为和分支上的尝试。
- [Issues](https://github.com/Foolyou/melody/issues) 记录需求变化的过程。保留问题、方案、取舍、结论和验收条件，也记录推迟或放弃的原因。
- [PR](https://github.com/Foolyou/melody/pulls) 是合入 `main` 的唯一途径。提交、评审、验证证据和合并结果在这里关联起来。

## 从需求到合并

1. 开始前核对 Wiki、相关 Issue 和当前代码。发现不一致时，记录预期与实际差异，区分实现缺陷和需求变更。不能用现有实现反推需求。
2. 新功能、缺陷和改进先建或复用 Issue。需求变更确认后更新 Wiki，在 Issue 中链接生效的修订。聊天中影响验收的决定也要回填 GitHub。
3. 从 `main` 建独立分支，每次提交聚焦一个目的。PR 关联相应 Issue 和 Wiki 修订。纯工程变更可以直接在 PR 说明目的和影响，同样需要验证证据。
4. 合并前核对验收条件，解决评审讨论，确认验证覆盖最新改动。禁止直接推送、强推或删除 `main`。

分支规则变更也走 PR。修改[规则集文件](.github/rulesets/main.json)不会自动更改 GitHub 设置。应用后须回读[线上规则](https://github.com/Foolyou/melody/rules/29415478)，在 PR 中记录核对结果。

## 隐私与安全

- 代码、配置、测试、文档、Wiki、Issue、PR、评论、分支名、提交记录等项目材料中不得出现本地隐私数据或真实凭据。示例和测试样例使用虚构数据或占位符。
- 隐去本机用户名、个人邮箱、含个人信息的路径、真实主机名、内网地址、设备标识和私人会话内容。Git 提交元数据中的作者邮箱和提交者邮箱可以保留。
- 访问令牌（Token）、API 密钥、密码、私钥、会话 Cookie 等凭据按最小权限配置，在运行时通过凭据管理器等安全渠道获取。不得硬编码或写入 URL、命令行参数、日志和错误信息。
- 访问或传递数据前核对授权，只使用任务所需的最少数据。向模型或第三方发送数据需单独核对允许发送的范围，不得把凭据放入提示词。
- 提交或发布前，用工具扫描可识别的敏感值，并检查生成文件、CI 输出、截图和附件。发现隐私数据先移除或脱敏。凭据一旦泄露，立即告知用户，优先撤销或轮换泄露的凭据，报告中不得复述原值。

## 代码与约束

- 尽最大努力不写代码注释。用命名、类型、结构和测试表达意图，设计取舍留在 Issue 或 PR。确有外部强制要求时只保留必要内容，在 PR 说明原因。
- 能确定性判定的约束应由工具执行。协作规则优先用 Git 和 GitHub 原生机制。技术栈确定后，为相应约束选用类型系统、lint、静态分析、自动化测试或证明系统，把合并前必须通过的检查接入 GitHub。
- `AGENTS.md` 和 skill 补充上下文、判断方法和操作入口。可自动判定的规则不能只靠提示词或人工记忆维持。

## 提交与验证入口

- [当前基准](https://github.com/Foolyou/melody/wiki/MVP-需求基准)只维护 pocket 目录下的网页、Windows Bot、Linux 中继和配套脚本。旧原生代码与构建流程已退役，按历史修订查阅。不要将真实设备、签名材料、账号或私人数据接入 CI。
- 按[交付流程](https://github.com/Foolyou/melody/wiki/验证与交付流程)执行。安装 Node.js 24，在仓库根目录运行 `npm ci --prefix pocket --ignore-scripts`。暂存拟提交内容后运行 `node ci/privacy.mjs $(git rev-parse origin/main) --staged` 和 `node ci/quick.mjs`。Windows 需 PowerShell 7 和桌面 Chrome。
- 提交后运行 `node ci/scope.mjs $(git rev-parse origin/main) $(git rev-parse HEAD)`。每个 PR 使用最新提交跑完整隐私、Linux、Windows 和桌面浏览器检查。记录时长、链接、失败与未执行项。仅在 Verification 成功且评审讨论解决后合并。
- 架构调整须说明兼容、迁移、回退和未覆盖风险。对照[安全与信任边界](https://github.com/Foolyou/melody/wiki/安全与信任边界)验证成功与拒绝路径。不得用真实用户内容做联调。不要将可信网页与不可信转发混为一谈。
- 保留既有分发范围约定，Melody 不在法国分发。
