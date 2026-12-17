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

日常界面在[台架真机](build.md#台架真机)复验，候选按范围保留无签名设备归档。只有涉及端侧存储、加密依赖、生命周期、工程、测试链或未识别输入时需要独立模拟器检查。主分支预热跳过模拟器。

工程为 [Melody.xcodeproj](../ios/Melody.xcodeproj)，共享方案为 `Melody`。在装有 Xcode、iPhone 17 模拟器运行时和 Rust 1.97.0 的 Mac 上，从仓库根目录运行下列命令。

```bash
rustup target add aarch64-apple-ios
case "$(uname -m)" in
  arm64) rustup target add aarch64-apple-ios-sim ;;
  x86_64) rustup target add x86_64-apple-ios ;;
esac
python3 -B ios/Scripts/check.py
bash ios/Scripts/verify.test.sh
bash ios/Scripts/verify.sh simulator
bash ios/Scripts/verify.sh device
```

- [GitHub Actions](../.github/workflows/verify.yml) 核验同一提交的 Apple 测试记录。预计有 Apple 测试时，首次查询后最多再等四次，每次间隔 20 秒。已启动的测试最多轮询 12 分钟，查询请求另计。未获得可信结果时由 GitHub 在 Intel Mac 上创建独立模拟器，测试后删除。Apple 明确报告失败时本轮直接失败。模拟器先编译，再对同一产物执行测试。运行 `bash ios/Scripts/verify.sh simulator 2` 可编译一次、在两台干净的模拟器上先后跑两次。模拟器创建、启动或 XCTest 在用例开始前等待系统无障碍服务超时时，最多重新创建一次。后者要求明确的初始化诊断和零用例报告。断言失败、用例已开始、缺少有效结果或存储异常时直接报错。设备检查生成临时的未签名 arm64 归档，核对平台、隐私清单、权限说明和资源。两项分别记录，不保存签名凭据和可安装包。
- Xcode Cloud 使用已关联的产品标识和托管签名。[检出后脚本](../ios/ci_scripts/ci_post_clone.sh) 仅在云构建中设置标识并校验 Rust 安装程序。`iPhone · Rust UI Tests` 的分支与文件条件由 Xcode Cloud 独立管理，见 [#45](https://github.com/Foolyou/melody/issues/45)。可手动指定分支运行。此工作流没有后续分发操作。`iPhone · Rust Internal` 保留手动启动，先核对分支和提交，再核对 TestFlight 构建号及测试组。根据实际加密实现处理出口合规。
- 两条测试路径都核对 XCTest 结果，要求实际通过至少一项且无失败和跳过。界面测试在重启时通过仅限 Debug 模拟器的检查确认保险库头和数据库存在，且数据库没有明文 SQLite 文件头。GitHub 模拟器还从应用容器外部独立核对。该抽查只验证文件头特征。测试脚本的故障演练无需 Xcode，不能替代真实模拟器。
- 真机记录安装版本、首次启动、输入恢复、锁定、相机、配对、授权与撤权。Wi-Fi、蜂窝、系统读屏分别记录实测情况。USB 用于设备操作与观察，业务流量走手机的实际网络。公开记录只保留脱敏结果。
