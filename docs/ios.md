# 在 iPhone 上使用 Melody

本版支持 iOS 17 及以上版本，界面用 SwiftUI 构建。配对、签名和传输由应用内的 Go 模块完成。手机和 [Mac 客户端](macos.md)各自配对，只承担 Client 职责。执行设备保留本机的 Codex 账号和执行权。

## 选择构建方式

| 目标 | 入口 | 需要的条件 |
| --- | --- | --- |
| 检查提交能否构建 | [Melody checks](https://github.com/Foolyou/melody/actions) 的 `ios` 作业 | 公开仓库使用标准 `macos-26` 运行器，无需 Apple 签名凭据 |
| 在模拟器体验 | 下载通过检查的 `Melody-iOS` 构建产物，解压其中的 `Melody-simulator-arm64.zip` | Apple 芯片 Mac、Xcode 和已启动的 iPhone 模拟器 |
| 在自己的 iPhone 调试 | 在 Xcode 打开 [Melody.xcodeproj](../ios/Melody.xcodeproj)，签名并运行 | Apple 芯片 Mac、Xcode、Go、自己的开发团队和已配对的 iPhone |
| 在 iPhone 上接收内测版 | [Xcode Cloud 和 TestFlight](#xcode-cloud-和-testflight) | Apple Developer Program 和单独授权的 Apple 工作流，GitHub 不持有签名凭据 |

GitHub 将公开仓库的[标准托管运行器](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)列为[免费计算资源](https://docs.github.com/en/billing/concepts/product-billing/github-actions)。更大型运行器、私有仓库和产物存储的计费边界不同。构建产物仅保留两天。设备目标的 `Melody-device-unsigned.zip` 供核对编译结果，缺少设备签名和描述文件，不能直接安装在手机上。

[Apple 账号个人开发团队](https://developer.apple.com/support/compare-memberships/)支持在自己的设备上开发测试，免费描述文件有效期为七天，过期后需重新签名安装。使用 TestFlight 或通过 App Store 分发需要加入 [Apple Developer Program](https://developer.apple.com/programs/)，标准费用为[每年 99 美元或当地价格](https://developer.apple.com/programs/enroll/)。不要把 Apple 账号密码、签名私钥、描述文件或 App Store Connect 密钥放进本仓库、PR、构建参数或日志。

## 取得 GitHub 构建产物

先在 [PR 检查摘要](ci.md#读懂-pr-结果)核对范围。仅完整 iOS 检查生成应用压缩包。复用时沿摘要链接进入原始运行。快速检查提供预览或界面截图。
1. 打开 [Actions](https://github.com/Foolyou/melody/actions)，在 Melody checks 里选择对应提交，核对分支、提交哈希和 `ios` 的结果。登录 GitHub 后，在运行摘要的 **Artifacts** 中[下载](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/download-workflow-artifacts) `Melody-iOS`。外层压缩包内有两个目标平台的应用和模拟器截图。
2. 开发期间由 PR 更新触发构建。产物过期后，有权限的维护者可以在原运行的 [30 天重跑窗口](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/re-run-workflows-and-jobs)内重新运行。
3. 当工作流合入默认分支后，还可从 **Actions → Melody checks → Run workflow** 选择可信分支[手动构建](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow)。无需添加 Apple 密钥。

## Xcode Cloud 和 TestFlight

1. 从 Git 克隆仓库，确认所选远程分支包含 `ios/Melody.xcodeproj` 和 `ios/ci_scripts/ci_post_clone.sh`。首次用 Xcode 打开工程，选择 Melody 应用目标、自动签名和开发团队。核对工程的 Bundle ID 与 App Store Connect 记录一致。按 [Apple 首次配置指南](https://developer.apple.com/documentation/xcode/configuring-your-first-xcode-cloud-workflow)创建工作流，仅授权访问此仓库。不要提交个人团队设置或 Xcode Cloud 生成的账户元数据。
2. 在 App Store Connect 的 **Xcode Cloud → Manage Workflows** 配置[触发条件](https://developer.apple.com/documentation/xcode/configuring-start-conditions)。常规开发分支开 PR 由 GitHub 自动检查。签名工作流选择 **Branch Changes → Custom Branches**。首版合入前仅为 `codex/melody-mvp` 和 `main` 开启自动和手动构建。合入后从两处移除临时开发分支，保留受保护的 `main`。不要向任意分支或外部 PR 开放签名。文件和文件夹按[内测分发](ci.md#内测分发)配置。首次手动启动时，先核对所选提交含有 iOS 工程。
3. 添加 **Archive**，平台选 iOS，Scheme 选 Melody，Deployment Preparation 选 **TestFlight (Internal Testing Only)**。在 TestFlight 建立内部测试组后，可在工作流的 **Post-Actions** 中[配置内部测试分发](https://developer.apple.com/documentation/xcode/distributing-your-xcode-cloud-builds-through-testflight)。未配置时，在 TestFlight 中把处理成功的版本加入内部组。根据应用实际使用的 Go 密码学模块回答[加密合规问题](https://developer.apple.com/cn/help/app-store-connect/manage-app-information/overview-of-export-compliance)，不要预设豁免。
4. Melody 不在法国分发。按[项目规约](../AGENTS.md#ios-与-macos-分发)，在 App Store Connect 的法国分发问题中选择“否”。当前客户端通过 Go 模块使用 Apple 操作系统之外实现的标准加密算法，升级依赖后应重新核对。
5. 在 Xcode Cloud 核对来源提交、归档及签名结果，在 TestFlight 内部组核对同一构建号。首次测试时，在 iPhone 上用受邀账号打开邀请邮件，通过 TestFlight 接受邀请并安装。需要停止自动分发时停用对应工作流。GitHub 的模拟器和无签名归档检查可继续运行。

Xcode Cloud 在临时检出目录内用 [Apple 提供的产品标识](https://developer.apple.com/documentation/xcode/environment-variable-reference) `CI_BUNDLE_ID` 配置两个应用目标。两个平台在 App Store Connect 使用同一应用记录，设备身份各自保管。开发团队、签名和导出由 Xcode Cloud 管理。不要将本机签名设置推到仓库。公共 GitHub 作业保留默认应用标识，验证无签名归档，不上传归档本体或原始日志。

[克隆后脚本](../ios/ci_scripts/ci_post_clone.sh)从 [Go 官方发布页](https://go.dev/dl/)取得与 `native/go.mod` 一致的 macOS 工具链，解压前核对 SHA-256，下载并校验模块。GitHub 的 macOS 作业复用该脚本。更新 Go 时须同步核对两种 Mac 架构的哈希。若脚本未运行，检查选中的工程路径、提交和脚本执行权限。若校验失败，保留失败状态并核对来源，不能跳过校验。

## 模拟器

从可信分支核对构建版本。先按[本机启动](../README.md#在-windows-本机启动)运行服务。在 Mac 上可在同机通过回环地址连接。其他设备使用明确指定的可达地址。

在解压应用包的目录执行以下命令。若有多台模拟器，请指定目标模拟器。

```sh
xcrun simctl install booted Melody.app
xcrun simctl launch booted app.melody.ios
```

## 真机开发签名

1. 在 Apple 芯片 Mac 安装带 iOS SDK 的 Xcode 26 和 Go 1.27.5。首次编译需取得 `native/go.sum` 固定的模块。工程通过构建阶段按目标平台编译静态库和应用图标。真机和模拟器分别选择 SDK、最低版本和平台专用的 Go 构建缓存。
2. 打开 `ios/Melody.xcodeproj`，选择 Melody 方案及应用目标。在 Signing & Capabilities 中启用自动签名，使用自己的开发团队和可用的独立 Bundle Identifier。仅在本地配置。修改身份会影响钥匙串访问，可能需要重新配对。
3. 在 Xcode 选择接入的 iPhone。按系统提示完成配对与开发者模式设置，然后运行应用。使用「中继」时只需手机能访问中继的 HTTPS 地址，不要求接入同一网络。要使用私网直连，请允许本地网络访问，确认电脑的证书覆盖私网地址。不要把手机的回环地址当作电脑。
4. 从可信终端核对协调端指纹和限时配对码。不要在中继、网页或第三方的输入框填写这些信息。参照[首次配对与会话操作](../README.md#在-iphone-和-mac-间接续)。

## 从源码验收

在仓库根目录准备 Node.js、Git、Go 和 Xcode。自动测试创建隔离的临时目录、合成项目、本地服务与一次性模拟器。运行结束后清理专用实例。Mac 需装有支持 iPhone 17 的 iOS 模拟器运行时。

```sh
npm ci --ignore-scripts
npm run verify
bash ios/Scripts/verify.sh
```

- `npm run verify` 运行 TypeScript 服务测试和 Go 原生通信联调，覆盖真实客户端协议、成员确认、Space 隔离、撤权和跨 Bot 任务。测试用同地址同外层证书的替代中继验证身份拒绝，再在已记录操作后断开连接，分别检查直连和恢复中继后的回执与执行次数。
- 打开两种外观下的空白配对页，核对扁平双音符、两颗小圆眼睛和分段控件的选中态。音符从横梁到符头使用同一种青蓝色 `#009DD4`，主按钮和选中项使用相同底色，文字采用与眼睛相同的深蓝色 `#002440`。浅色外观中的文字链接加深至 `#0076A9`。核对配对按钮在输入不完整时不可用，审批页的拒绝操作仍为红色。图标和应用内标志来自[同一份矢量图](../ios/Melody/Assets.xcassets/MelodyMark.imageset/Note.svg)。
- `bash ios/Scripts/verify.sh --smoke` 只运行配色与配对页的深浅外观测试，不启动服务，不归档。完整路径仍需执行下列验收。
- `verify.sh` 编译设备 Release 目标，运行单元和界面测试。通过 `simctl` 分两次设置一次性模拟器的系统外观，检查实际截图的背景明暗、选中项底色与字色。界面测试在专用模拟器中执行中继配对、审批、追加要求、重启、选择仅中继、新建并发送、撤销本机授权和再次启动。再构建独立的模拟器 Release 包并检查应用内是否混入测试材料。公开产物只包括两个应用压缩包和通过允许名单选取的合成页面截图。原始测试结果、临时身份和调试应用保留在隔离目录内并随测试清除。
- 真机签名、钥匙串与本地网络提示、锁屏切换、蜂窝网络和真实模型任务需要分别记录。不能用模拟器结果替代真机验收。

## 故障处理

- **核验失败。** 确认电脑的监听地址、证书覆盖范围、时间和服务版本。只从可信终端读取协调端指纹。首次请求只发送随机挑战，核验协调端双签名和连接绑定后才发送加密的配对材料。
- **连接中断。** 先在「管理 → 操作回执」查是否已记录，再查原会话与执行设备。只有提交两分钟后再次查到未记录，才会显示移除本机记录的选项。移除不会中止任务，再次提交会生成新的请求。中继异常时回到可达的可信网络，切回直连核对。请勿关闭证书校验或重复批准。
- **换机或撤权。** 在管理端撤销旧身份，重新邀请新设备。仅移除本机凭据不能撤销服务器上的旧权限。换机、证书轮换和中继配置变化均不应自动接受新身份。
