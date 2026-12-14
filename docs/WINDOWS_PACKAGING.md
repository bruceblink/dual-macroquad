# M5-4A Windows x64 原生便携开发包契约

## 范围与候选目标

原生 Windows x64，Rust target x86_64-pc-windows-msvc，优先验收 Windows 11 x64。不是已验证的最低系统版本承诺；Windows 10、ARM64、32 位、Wine、虚拟机及实体设备之间不能互相替代验收。PE 文件头中的 OS/subsystem 版本仅是结构观察值，不代表最低系统支持。

本切片提供便携 ZIP，不创建 MSI、MSIX、注册表安装、服务、系统级安装、Authenticode 签名、Microsoft Store 提交或 GitHub Release。现有 Linux 和 macOS 打包契约保持独立。正式签名、可信发布及许可证审核仍遵循 RELEASE.md。

## 原生构建

在可信 Windows 11 x64 设备上准备 Python 3.12+、Git、原生 MSVC Rust 工具链、Visual Studio C++ Build Tools 与 Windows SDK。进入 x64 Developer Command Prompt 或 Developer PowerShell。检查：

~~~powershell
rustc -vV
where.exe cl.exe
where.exe link.exe
$env:VSCMD_ARG_TGT_ARCH
$env:WindowsSDKVersion
~~~

使用原生 x64 Python/Rust；构建入口检查 Windows 进程与宿主架构（IsWow64Process2）、Rust host、x64 MSVC 开发环境、链接器及 SDK。拒绝 Linux、ARM64 仿真或 GNU 工具链路径。实际 SDK/工具版本写入元数据，未将未知 SDK 视为已验证。

从仓库根目录执行，输出目录必须不存在：

~~~powershell
$sha = (git rev-parse HEAD).Trim()
$out = Join-Path $env:TEMP "dual-windows-dev"
python -B scripts/package_windows.py build --revision $sha --out $out
python -B scripts/package_windows.py verify $out --expected-revision $sha
~~~

依赖全部下载后可加 --offline。构建从指定 Git commit 生成精确源码归档，重建 Git tree 后解包到独立临时目录，执行锁定的 Cargo Release build，显式 MSVC 目标与链接器。以 CARGO_ENCODED_RUSTFLAGS 设置 -C target-feature=+crt-static，目标是不额外分发 MSVC 可再发行运行库；这是编译策略，不是免除所有系统 DLL 或已验证的静态链接结论。实际 PE 导入表继续检查，原生加载仍需专项验收。工具不包含系统 DLL，也不从互联网下载单独 DLL。

VERSION 使用与 Linux/macOS 相同的项目 SemVer 核心及可选 prerelease 语法（不含 build metadata）；校验回读源码 workspace、Cargo.lock 和 CHANGELOG。输出文件前缀 dual-dev-vVERSION-SHA12-windows-x64-msvc。包含一个二进制 ZIP、一个精确 Git -source.tar.gz 和 SHA256SUMS。ZIP 中的内容固定：

~~~text
dual-dev-vVERSION-SHA12-windows-x64-msvc/
  bin/
    dual-client.exe
    dual-relay.exe
  LICENSE
  RUN.md
  DEPENDENCIES.json
  BUILD.json
~~~

ZIP 按固定成员顺序和时间戳归档；不承诺不同 Python/zlib、编译器或系统环境的位级产物一致。BUILD.json 记录提交、tree、目标、构建命令、实际工具链与 SDK、CRT 策略、PE 观察值、源码及每个有效载荷哈希。DEPENDENCIES.json 是目标 Cargo 解析元数据，不是已批准 SBOM 或完整对应源码清单。

## 验证与拒绝策略

verify 可在 Linux、macOS 或 Windows 运行，仅验证结构与本地完整性，不执行包内二进制。要求调用者提供独立核对的完整 commit SHA。检查两归档哈希、精确 ZIP 成员集合、普通文件类型、路径、大小、重复、加密条目，重建源码 commit/tree，核对 Cargo.lock、LICENSE 与运行说明。

PE 检查要求 MZ/PE、x64、PE32+、可执行映像而非 DLL、合法节边界和可执行入口。允许客户端 GUI 或 Console 子系统；Relay 必须 Console。检查直接 import 和现代 RVA delay import 描述符、名称及表边界、拒绝非系统候选 DLL、路径式导入、未审查的外部 DLL、动态 MSVC vcruntime/msvcp 依赖及 Authenticode 证书表。系统 DLL 允许列表和 API-set 名称规则只是保守契约；不能证明导入的函数或动态加载库在实际 Windows 版本可用，也不能替代 Windows Loader。真实原生构建遇到新 DLL 必须审查和更新测试，而非跳过门禁。

BUILD.json 保留 signing=unsigned-development、crt_policy=static-msvc、runtime_verified=false、license_audit=pending、publication_authorized=false。散列与结构不能证明发布者身份，也不能证明没有恶意代码。

## M5-4B 实际运行专项

在可信原生 Windows x64 上从新目录解包（不覆盖既有安装），核对包哈希，记录实际 Windows 版本、设备、SDK、Rust、构建日志和依赖信息。不得关闭 SmartScreen、安全软件或绕过系统策略；遇到拒绝启动、签名警告或缺失 DLL 时如实记录并停止。

1. 原生 build 和 verify 通过；检查 MSVC 目标下的实际两 EXE。
2. 正常启动游戏，检查窗口、键鼠、缩放/高 DPI、模式菜单、本地比赛、焦点与音频。
3. 在两个独立游戏进程使用本机 Relay，完成三回合、双方重置、再战、超时、断线与重新连接；核对终局状态摘要和生命周期日志。
4. 单独记录物理设备、系统版本和音频证据；不把类型检查、PE fixture 或 Linux 窗口测试冒充原生 Windows 验收。

M5-3B Apple Silicon 原生验收仍保留。M5-4A 可在其环境尚未具备时独立推进，不降低任一平台验收或正式发行门禁。Linux 已知 quad-rand 通知材料缺项、完整对应源码及各平台依赖/素材审核仍待完成。

常规 CI 只增加 15 项纯 Python/Git PE/ZIP 结构回归和三个精确打包输入路径，不新增 Windows/macOS Job、矩阵、SDK 安装、缓存或自动上传。跨目标 Rust 类型检查为专项执行，不能替代真实链接与运行。
