# 在 Mac 上接续 Melody 会话

Melody 支持 macOS 14 及以上版本。Mac 应用只承担 Client 职责。它与 iPhone 使用同一个协调端，各自配对。工作由获准的执行设备继续运行，Mac 无须安装 Codex 或本机 Manager。

## 安装与配对

1. 在 Mac 打开 TestFlight，使用已受邀的 Apple 账号选择 Melody 的 **macOS** 构建。核对版本、来源和平台。开发签名调试见下方。GitHub 的本地签名归档用来核验构建，不能代替 Apple 内测包。
2. 在已配对的管理端选择目标 Space，打开「管理 → 邀请客户端加入此空间」。在 Mac 输入可达的服务地址、协调端指纹、一次性配对码和设备别名。配对前从可信终端或管理端独立核对协调端指纹。「中继」可在外网完成首次配对。「直连」使用可信私网地址。默认自动优先直连，可在「管理 → 连接与身份」手动限定路径。
3. 对照 Mac 显示的设备指纹，在管理端批准加入。首台设备或确需全部空间权限时，在协调端交互终端运行 `npm run pair` 取得管理员配对码。每台设备使用新码。
4. 在侧栏选择 Space 和会话。会话列表与正文并排显示，打开待办后核对原命令、执行设备和项目，再批准或拒绝。已有 Codex 桌面会话的[读取和接续限制](desktop-codex.md)仍然适用。

| 快捷键 | 操作 |
| --- | --- |
| ⌘N | 新建会话 |
| ⌘1、⌘2、⌘3、⌘4 | 切换会话、待办、Bot、管理 |
| ⌘R | 刷新工作空间 |
| ⌘Return | 发送消息或追加要求 |

网络中断后先核对「管理 → 操作回执」和原任务执行记录。切换到中继仍须验证协调端与中继身份。退出会撤销本机授权，仅移除配对时还需从已授权的管理端撤销。其他设备保留自身的配对。

## 签名与构建

两个平台共用 [Xcode 工程](../ios/Melody.xcodeproj)、[Go 通信模块](../native)和[音符矢量图](../ios/Melody/Assets.xcassets/MelodyMark.imageset/Note.svg)。Mac 使用原生 SwiftUI 窗口和独立的 `MelodyMac` 方案，iOS 继续用 `Melody`。Mac 应用沙箱只允许发起网络连接，身份保存在[数据保护钥匙串](https://developer.apple.com/documentation/security/ksecusedataprotectionkeychain)。构建和分发都不向仓库或 GitHub 提供签名凭据。

- 在 Xcode 26 打开 `ios/Melody.xcodeproj`，选择 **MelodyMac → My Mac**，为应用选择自己的开发团队和可用的 Bundle ID。使用自动签名，安装 Go 1.27.5 后运行。开发设置留在本地。签名身份不同可能需要重新配对。
- Xcode Cloud 从同一 App Store Connect [应用记录](https://developer.apple.com/help/app-store-connect/create-an-app-record/add-platforms/)取得产品标识和签名团队。为 Mac 选择独立的[归档操作](https://developer.apple.com/documentation/xcode/creating-a-workflow-that-builds-your-app-for-distribution)，平台为 macOS，方案为 `MelodyMac`，仅分发给获准的 TestFlight 内部组。与 [iOS](ios.md#xcode-cloud-和-testflight) 共用分支限制和[分发规约](../AGENTS.md#ios-与-macos-分发)。
- 需要完整 macOS 验证的 PR 使用 [Melody checks](https://github.com/Foolyou/melody/actions) 的 `macos` 作业。核对源码提交、沙箱权限、双架构可执行文件以及应用图标。不要通过停用系统安全检查或改用明文存储来运行本地签名构建。

## 从源码验收

在 macOS 14.4 或更高版本的 Apple 芯片 Mac 上准备 Xcode、Go 和 Node.js，执行以下命令。窗口截图测试需要 macOS 14.4 起提供的本进程窗口接口。

```sh
npm ci --ignore-scripts
npm run build
bash ios/Scripts/verify_mac.sh
```

只看界面时在上述最后一条命令加 `--smoke`，保留隔离测试，跳过 Release 归档。检查范围、截图和复用记录见[开发验证与交付](ci.md)。

完整脚本使用本地签名归档 arm64 和 x86_64，检查权限、图标与发布包内容，在 Apple 芯片运行器启动原生测试宿主。测试进程使用独立的临时凭据容器和隔离的协调端，验证错误指纹、邀请和独立身份、授权前隔离、跨设备同步、越权拒绝、审批去重、追加要求、恢复、中继切换、新会话、跨空间隔离、撤权、仅从本机移除与退出。仅截取测试进程自己创建的空白配对窗口和浅色、深色外观下的合成工作区。导出内容限于这三张图、两个平台的图标和本地签名应用包。核对两端图标的白底、青蓝色双音符、两颗圆眼睛和四周留白。对照两张工作区截图，确认选中会话、批准按钮和拒绝按钮能清楚区分。外层压缩包内的 `Melody-macOS-universal-local.zip` 供检查使用。

Apple 正式签名下的钥匙串读写、Intel 硬件运行、实际网络、系统锁屏和真实 Codex 工作需单独验证。在两台已授权设备上提交同一审批时，检查执行端只执行一次，原会话能查看最终回执。任一设备被撤销后均应失去后续访问。
