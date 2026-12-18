# iPhone 客户端

[验收标准](https://github.com/Foolyou/melody/wiki/iOS-客户端) · [实现与验证进度](https://github.com/Foolyou/melody/issues/41) · [通信协议](wire.md)

支持 iOS 17 及以上的 iPhone。与 Android 共用 Rust Client SDK、NSH 界面和配对协议。工作站运行在 Windows 上。Swift 只负责系统集成，包括应用启动、文件保护、扫码、网络状态和前后台通知。

## 从 TestFlight 开始

1. 在已获授权的内部测试账号中选择 0.2.0 系列。早期 0.1.0 原型使用另一套协议和存储。原有数据不自动迁移，新版需重新配对。
2. 打开 Melody，设置这台手机独立的主密码。短暂切换应用时，任务预览会被遮挡。返回配对页可继续输入。退出配对、输入超时、锁定或结束进程后，需重新输入有效邀请。
3. 在可信网络中，按[两个项目示例](../README.md#先跑通两个项目)创建演示工作站。点「连接已有工作站」，扫码或输入邀请，核对后点「请求加入」。没有相机权限时可手动输入。局域网接入需要系统允许本地网络访问。
4. 两端核对设备指纹、权限、项目和期限。验证只读设备不能审批。用限时操作授权验证追问、批准和拒绝，再到电脑核对同一线程和另一个项目。连接中断时先核对执行记录。
5. 测试结束后从可信端撤销临时授权，停用专用的演示实例。保留原有设备、工作站和用户数据。

工作区需主密码解锁，身份密钥另受本机钥匙串保护。客户端目录启用完整文件保护并排除系统备份。普通草稿和缓存使用加密工作区。邀请码不写入工作区。

## 构建和排错

日常修改在 Linux 验证工程、签名隔离、资源引用、Swift 语法、C 头和脚本故障处理。语法检查不做 Apple SDK 类型检查、链接、模拟器或真机验证。GitHub 不调度 macOS，不查询或等待 Apple 工作流。Xcode Cloud 的两个自动流程已停用，历史手动入口保留。未经新的明确决定不启用云端构建。

### 发布前检查

从上次实测的 iOS 构建记录查找对应源码提交。把下方的 `PREVIOUS_SHA` 换成该提交的十六进制值。在任意开发机可查看累计影响，命令不会安装或签名。缺少可信基线时省略提交参数，范围按全部项目计算。

```bash
node ci/ios-release.mjs PREVIOUS_SHA
```

仅在获准使用的本地 Mac、目标版本的干净工作树运行原生验证。需要 Node.js、Xcode、Swift、Clang、Python 3、Rust 1.97.0 和对应的 iPhone 17 模拟器运行时。工程为 [Melody.xcodeproj](../ios/Melody.xcodeproj)，共享方案为 `Melody`。

```bash
rustup target add aarch64-apple-ios
case "$(uname -m)" in
  arm64) rustup target add aarch64-apple-ios-sim ;;
  x86_64) rustup target add x86_64-apple-ios ;;
esac
node ci/ios-release.mjs --verify PREVIOUS_SHA
```

- 每次准备新安装包都验证未签名 arm64 归档，核对平台、权限说明、隐私清单、图标和锁屏资源。历史基线无法确认、上一版本未完整实测或基线不在当前提交历史中时用 `node ci/ios-release.mjs --verify` 全验。
- 涉及本地存储、加密、依赖、生命周期、工程、测试链、界面测试或未知输入时，还要执行模拟器验证。单独排障可用 `bash ios/Scripts/verify.sh device` 或 `bash ios/Scripts/verify.sh simulator`。加参数 `simulator 2` 可在两台临时模拟器上复用同一构建。仅设备初始化失败或有明确诊断且尚未运行用例的无障碍服务超时可重试一次。
- 三项交互用例均需通过，失败、跳过和结果缺失会阻断验收。检查重启锁定、输入清理、地址约束和测试数据库文件头。文件头抽查只用于识别明文 SQLite 文件头。
- 单列来源提交、签名、测试组、真机安装版本、前后台、相机、配对、授权与撤权。Wi-Fi、蜂窝、系统读屏按实际覆盖情况记录。USB 用于本地操作与观察。按[台架要求](build.md#台架真机)保护用户数据。
- 缺少原生环境或有效真机证据时维持已验收版本，不发布新 iOS 包。其他平台可按各自验收推进。签名材料和设备信息不得进入仓库或公开 CI。
