# M5-3A macOS Apple Silicon 开发包契约

## 范围与候选目标

只允许在原生 Apple Silicon macOS 13.0 或更新宿主构建，Cargo target 为 aarch64-apple-darwin，候选部署目标为 macOS 13.0。此选择是开发契约，不是已验收的最低 macOS 版本；Intel、Universal、真实 Mac 设备与不同系统版本仍须单独验收。

该模式不改变 Linux package_native.py、V1 协议、规则、Cargo.lock 或版本。它不创建正式签名 Tag、Developer ID 签名、公证、DMG、PKG、Mac App Store 提交或 GitHub Release。开发者本地 ad-hoc 签名仅用于正常 Apple Silicon 代码完整性要求，不等同可信发布者签名。

## 原生构建

在可信 Mac 上安装 Xcode Command Line Tools、Git、Rust（原生 arm64 toolchain）、Python 3.12+。检查工具链及 SDK：

~~~bash
uname -m
sw_vers
rustc -vV
xcrun --sdk macosx --show-sdk-version
xcrun --sdk macosx --find clang
~~~

从新仓库根目录执行；输出目录必须不存在。

~~~bash
SHA="$(git rev-parse HEAD)"
python3 -B scripts/package_macos.py build --revision "$SHA" \
  --out /tmp/dual-macos-dev
python3 -B scripts/package_macos.py verify /tmp/dual-macos-dev \
  --expected-revision "$SHA" --native
~~~

如依赖已全部下载，可加 --offline。脚本从明确 Git commit 取得精确源码，重建 tree 并核对，提取至临时目录。使用本机 arm64 Rust、xcrun 指定 SDK 与 Clang，设置 MACOSX_DEPLOYMENT_TARGET=13.0，锁定构建 dual-client/dual-relay。记录实际 rustc、Cargo、SDK、系统版本和 Clang，不把未测试的 SDK 视为受支持。

输出名称为 dual-dev-vVERSION-SHA12-macos-arm64，包含二进制 tar.gz、精确 Git -source.tar.gz 及 SHA256SUMS。二进制归档中的 App Bundle：

~~~text
Dual.app/
  Contents/
    Info.plist
    MacOS/
      dual-client
      dual-relay
    Resources/
      LICENSE
      RUN.md
    _CodeSignature/
      CodeResources
BUILD.json
DEPENDENCIES.json
~~~

Info.plist 的开发 Bundle ID 固定为 io.github.bruceblink.dual.dev；CFBundleExecutable=dual-client、CFBundlePackageType=APPL、CFBundleShortVersionString 为 workspace 的数值核心（例如 0.1.0），预发行时 DualDevelopmentVersion 保留完整版本（例如 0.1.0-preview.1），归档名及 BUILD.json 同样保留完整版本、CFBundleVersion=1（开发包占位，不是 App Store build 序列）、LSMinimumSystemVersion=13.0。当前使用系统默认图标，无自定义 entitlement。应用内只有本地播放音频，不增加麦克风或其他敏感权限。Relay 仍只监听 loopback。

按 Apple 的嵌套代码签名顺序先签 Relay，再 ad-hoc 签整个 App；签完后不改变 App 内容。BUILD.json、DEPENDENCIES.json 置于包外层目录而非 .app 内，避免签名自引用。原生构建使用 codesign --verify --deep --strict、独立 Relay 验证与 Signature=adhoc 检查，并在归档后重建文件集合再验签；不使用 --deep 强制签名、不使用发布密钥。参考 [Apple TN2206](https://developer.apple.com/library/archive/technotes/tn2206/) 和 [Bundle configuration](https://developer.apple.com/documentation/bundleresources/bundle-configuration)。

## 验证边界

不依赖 Mac SDK 的结构检查可以在 Linux 上执行 verify（不加 --native）。检查精确归档成员、权限、哈希、源码 commit/tree 和 Cargo.lock，Info.plist 约定，thin arm64 Mach-O、MH_EXECUTE、macOS LC_BUILD_VERSION、实际最低版本不高于 13.0、SDK 不低于目标、嵌入签名容器边界及依赖路径。直接依赖只允许 /usr/lib/ 或 /System/Library/，拒绝 @rpath、Homebrew 或未随包提供的私有 dylib；若真实 Mac 构建需要其他库，须另行设计并验收，不能绕过检查。结构测试不验证签名密码学、dylib 实际加载、运行或 notarization。

BUILD.json 包含 signing=ad-hoc-local-only、notarized=false、runtime_verified=false、license_audit=pending、publication_authorized=false。DEPENDENCIES.json 只记录此 macOS 目标的 Cargo 解析元数据，Linux 通知审计不能替代 macOS 的系统库、资产和依赖审核。源码与哈希不能替代可信来源及正式签名。

## M5-3B 原生运行验收

### 可复跑窗口启动烟测

在已登录的 macOS 图形桌面会话中执行下列命令。需要本机 Apple Silicon、Xcode Command Line Tools（含 Swift）、Python 3.12+。输出目录必须不存在：

~~~bash
python3 -B scripts/smoke_macos.py /tmp/dual-macos-dev \
  --expected-revision "$SHA" --out /tmp/dual-macos-window-smoke
~~~

工具复核精确源码、归档和实际 staged App 签名；启动独立包内进程（非 Finder/open），禁用设置持久化。连续观察到同一个可见普通窗口至少一秒后结束该测试进程。退出码 0 为窗口启动专项通过，1 为失败，2 为桌面不可用。SMOKE.json 记录归档身份与窗口结果；尝试启动进程时创建 client.log（即使启动或窗口检查失败也保留日志）。不采集屏幕内容，不注入输入，不请求隐私权限；如果无法访问 WindowServer，不启动客户端。不能据此推断像素正确、物理音频、HiDPI、双窗口对局或正式发行已验证。见 [烟测工具验收记录](acceptance/macroquad/2026-12-15-m53b-window-smoke.md)。

### 完整运行验收

仅在已验证来源的本地开发包上执行；不关闭 Gatekeeper，不更改 quarantine 属性，不使用 sudo 安装。按包内 RUN.md 解包到新目录。

- 原生 build 与 verify --native 均通过；记录完整 commit、归档 SHA-256、SDK、系统版本、Apple Silicon 机型、codesign 和 Mach-O 检查结果。
- 从 Finder 及 open -n 启动实际 Dual.app；确认窗口、缩放、高 DPI、模式菜单、键鼠、失焦及音频播放。若系统拒绝启动，记录错误并停止。
- 实际双窗口本机联机：从包内启动 dual-relay，两个独立游戏进程进入模式 5；完成完整比赛、双方重置、再战、超时、断线和重新连接，核对生命周期日志、状态摘要和截图。
- 原生音频与实际设备测试独立记录；未覆盖的 OS 或设备明确标注。正式发行仍需对应源码、第三方通知、可信签名、公证（如适用）及 RELEASE.md 门禁。

M5-3A 只在 Linux 完成结构/负例测试及真实 LLD arm64 Mach-O 测试文件解析。M5-4A 补充 aarch64-apple-darwin 锁定工作区类型检查通过，见 [跨目标专项记录](acceptance/macroquad/2026-12-14-m54a.md)。2026-12-15 已完成 Apple Silicon 原生构建、codesign ad-hoc 签名和独立结构复核，见 [M5-3B 部分验收记录](acceptance/macroquad/2026-12-15-m53b-build.md)。原生窗口启动工具已实现；当前执行环境的 WindowServer 不可用，实际 GUI、物理音频与双窗口运行验收尚未通过。常规 CI 只增加纯 Python/Git 测试，不安装 macOS SDK、不新增平台 Job。
