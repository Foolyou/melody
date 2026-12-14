# 开发验证与交付

[流程约定](https://github.com/Foolyou/melody/wiki/验证与交付流程/9522b97018130590068a30e4b3a88e3d86471dc3) · [工作流](../.github/workflows/checks.yml) · [选择规则](../scripts/ci/policy.mjs) · [验证记录](https://github.com/Foolyou/melody/issues/26)

## 提交之前

在工作树根目录使用 Node.js 24.15 或以上版本，先运行 `npm ci --ignore-scripts`。未提交时用 `npm run ci:plan` 查看相对 HEAD 的改动，包含未跟踪且未忽略的文件。检查整个分支时先更新基准引用，然后显式指定基准，例如 `npm run ci:plan -- origin/codex/melody-mvp`。本地只预测文件范围，托管端还核对合并结果、触发来源和分支。

| 目的 | 运行 | 检查内容 |
| --- | --- | --- |
| 快速看图标 | `npm run preview:icon` | 核对色值、对比度和位置。打开 `ios/build/preview/sizes.png` 看两种背景和四档尺寸 |
| 测试分流与验收 | `npm run test:ci` | 使用临时 Git 仓库、合成事件和记录，覆盖改名、删除、漏跑、过期与来源异常 |
| 本地完整服务检查 | `npm run verify` | 隐私、流程、图标、格式、类型、服务与 Go 通信，需 Go 1.27.5 |
| 快速看原生界面 | `bash ios/Scripts/verify.sh --smoke` 或 `bash ios/Scripts/verify_mac.sh --smoke` | 需 Apple 芯片 Mac 和 Xcode。iOS 验证配对页与深浅外观。Mac 先执行 `npm run build`，用隔离服务验收界面。截图在 `ios/build/smoke` |
| 完整原生验收 | 先 `npm run build`，再按平台运行上面不带 `--smoke` 的命令 | [iOS 归档、模拟器与交互](ios.md#从源码验收)和 [Mac 双架构、沙箱与应用测试](macos.md#从源码验收) |

视觉修改先看预览，再确认原生输出。构图、品牌色等验收标准也发生变化时，一并更新预期与测试，进入完整检查。

## 读懂 PR 结果

`plan` 对实际合并树与基准树做完整 Git 比较，执行隐私检查、流程测试，必要时先发布 `Melody-preview`。摘要会列出本次选择及原因。普通同仓 PR 按下表执行，文档可随同修改。

| 范围 | 条件 | 后续检查 |
| --- | --- | --- |
| `docs` | 仅 README、协作规约、PR 模板、docs 下的 Markdown | 核对文档内容和引用，免原生与服务作业 |
| `icon` | 仅共用 Note.svg | macOS 用项目原生脚本导出并检查 11 个图标，上传两张大图 |
| `theme` | 指定主题色，可含图标 | 双端原生快速测试，不生产安装包 |
| `mac`、`phone` | Mac 独立视图、Mac 测试或 iOS 独立测试 | 对应平台完整检查 |
| `service` | 仅指定的独立服务测试 | Windows 与 Linux 验证，包含 Go 依赖与漏洞检查 |
| `full` | 集成分支、主线推送、手动运行、依赖、共享实现、未知文件、删除、改名、来源或范围不明 | 服务验证与两个原生平台的完整检查 |

每次都看 `accept` 和整条运行的结论。只有计划所需的作业均成功、其余作业按计划跳过时才能通过。取消、缺失与失败需要处理。公开产物只保留两天。公开作业不使用 Apple 签名身份，不上传原始日志、测试夹具、临时数据或完整测试结果包。

## 避免重复检查

任务 PR 直接提交到已有实现所在的分支。向 MVP 集成分支快进前确认 PR 的提交和基准仍一致、评审已解决、验收通过。不要为每个配套修复新建一层 PR。主线始终走 PR。

仅在 `codex/melody-mvp` 到 `main` 的首次运行中查找六小时以内、已快进合入的完整任务 PR。核对工作流、来源、提交、Git 树、通过记录与两端产物，再在实际运行器上分别核对镜像、系统、架构、Node、npm、Go、Xcode、SDK 与适用的模拟器运行时。匹配时点摘要里的原始运行链接下载。查询失败或缺失记录时重新验证。缓存仅保存 npm 下载内容与 Go 模块或编译缓存，缓存命中不能替代测试。

使用已登录的 GitHub CLI，在仓库目录执行 `npm run ci:status -- RUN_ID`，把 RUN_ID 换成 Actions 链接末尾的数字。加 `--watch` 可以等待结束。耗时表中 wait 从作业建立算到取得运行器，可能包含等待上游作业的时间。execution 仅计实际执行。重试中沿用的旧作业显示为 carried forward。并行时间不用相加。

确认由托管资源不足造成取消时，核对最新提交后只重试受影响的作业。测试自身报错时先定位原因。对复用有疑问时重新运行整条集成工作流，或等工作流进入默认分支后从可信分支手动完整构建。需要回退时通过 PR 恢复全量工作流，不降低验收要求。

## 内测分发

遵循 [Xcode Cloud 与 TestFlight](ios.md#xcode-cloud-和-testflight) 的分支和签名限制。按[七条触发规则](https://github.com/Foolyou/melody/wiki/验证与交付流程/5cabdaf6f25bfb79b4e2b44bb3989100a23eaa84#xcode-cloud-的触发范围)配置六个目录和文件名 `.gitattributes`。目录保留末尾的 `/`。工程使用 `ios/BuildScripts/` 中的脚本渲染图标、编译原生模块、检查安装包中的测试数据。独立验证命令仍在 `ios/Scripts/`。不要把整个验证目录加入签名条件。

`npm run ci:plan` 给出匹配的文件数。遇到删除、改名或无法识别的文件类型时，需人工核对变更前后的目录。`npm run test:ci` 会把工程引用的脚本与纳入签名的脚本目录逐一比对。云端配置需要保存后重新打开，在 App Store Connect 回读核对。推送到受信分支后检查实际触发结果。若归档输入已经改变却未见对应提交的构建记录，先查启动条件，再从同一受信分支手动补发。交付时分别核对源码提交、Xcode Cloud 状态、两个平台内部组可用的构建号及实际设备结果。

回退目录迁移时，先让原受信分支对任何文件变更启动构建，再通过 PR 一起恢复工程、构建脚本、缓存和验证路径。保留手动入口与内部测试组限制。
