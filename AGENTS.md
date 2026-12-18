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

- 按 [验证与交付流程](https://github.com/Foolyou/melody/wiki/验证与交付流程) 选择验证项。暂存拟提交的改动后运行 `node ci/privacy.mjs $(git rev-parse origin/main) --staged`。工具只覆盖既定模式，另行检查附件、机器相关数据和生成物。
- MVP 迭代先在本地取得结果。暂存后用 `node ci/quick.mjs`，Windows 客户端加 `--app`。可信新工作树可按[快速反馈](docs/build.md#快速反馈)加 `--seed`，只复用本地构建依赖。向用户先给可用版本或复测结果，分列候选和交付进度。多个 PR 存在包含关系时，用 `git merge-base --is-ancestor` 核实，逐项对照验收条件，仅对覆盖全部目标的最新候选启动完整验证。独立变更分别处理。
- 按[构建与复测](docs/build.md)区分本地开发、草稿和待评审候选。草稿的 `Draft feedback` 不能替代候选的 `Verification`。本地用 `node --test ci/scope.test.mjs` 和 `python -IB ci/mobile.test.py` 验证范围与台架保护规则，提交后用 `node ci/scope.mjs $(git rev-parse origin/main) $(git rev-parse HEAD)` 复核范围。改名、删除和未知输入按工具结果执行。记录真实 PR 上的范围、耗时、复用来源及未验证项。检查失败、取消或缺失时先排查原因。
- Windows 和 Android 按 [首版实施与验收](https://github.com/Foolyou/melody/wiki/首版实施与验收) 复测。移动端日常交互优先用[台架真机](docs/build.md#台架真机)。仅在已获明确授权、同平台 USB 目标唯一并核对来源提交和安装版本后操作。不得接入公开 CI，不上传设备标识、界面内容或签名材料。模拟器另行选择并核对目标，分列真机、模拟器、Wi-Fi、蜂窝网络和未执行项。禁止用 USB 业务转发替代网络验收。
- MVP 禁用自动云端 macOS 构建、预热和回退。PR 在 Linux 运行 `python3 -B ios/Scripts/check.py`、`bash ios/Scripts/portable.sh` 和 `bash ios/Scripts/verify.test.sh`。按 [iOS 客户端](https://github.com/Foolyou/melody/wiki/iOS-客户端)单独验收原生版本。以最后实测的 iOS 源码提交为基线，按 [iOS 构建说明](docs/ios.md)核对累计变更。无可信基线时执行全部原生项。
- iOS 原生验证可使用获准的本地 Mac，或在 Codemagic 免费 M2 上手动运行未签名归档和独立模拟器检查。先核对本仓库受信任分支的工作流和源码，执行后核对实际提交。不启用远程访问、付费、签名、产物上传或发布。不得自动启动 Xcode Cloud。原生或真机证据不足时暂停 iOS 出包，其他平台按各自证据推进。
- Melody 不在法国分发。获准填写 App Store Connect 出口合规问卷时，法国分发项直接选「否」，无需重复确认。除非项目负责人变更分发范围，后续版本沿用。依据当前构建及其依赖和 [Apple 加密文稿要求](https://developer.apple.com/cn/help/app-store-connect/reference/app-information/export-compliance-documentation-for-encryption/)核实加密分类，分发范围与加密分类分别判断。

## 验证与架构演进

- 每项改动都要有与风险相称的验证，包括文档、配置和规约。通过正常使用入口核验，在 PR 记录版本、环境、步骤、预期、实际结果及可复核的输出或链接。分清通过、失败和未执行，说明遗漏的影响。关键条件未验证或验证失败时不合并。
- 标明受影响的架构边界，验证必须保持的行为。例如涉及委派时，对照 [Space 与授权](https://github.com/Foolyou/melody/wiki/Space-与授权)，同时验证获准操作能完成、越权操作会被拒绝。
- 收益明确时可以重构或替换现有架构。在 Issue 或 PR 里给出改动前后的对照，说明哪些约束保留、哪些调整，以及兼容、迁移和回退方式。同步更新受影响的规约和验证，证明收益及新旧边界符合预期，验证通过后再合并。不得为迁就实现而跳过或削弱验证。
