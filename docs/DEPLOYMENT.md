# Dual 构建与部署手册

## 适用范围

Dual 当前是 Rust + Macroquad 原生桌面游戏。仓库包含本地客户端、规则、协议、会话、本机回环 Tokio Relay 原型及独立网络客户端 worker，不包含公网服务、Web 部署或 OCI 镜像。无需 Java、Gradle 或 JVM。

## 从源码构建

使用 Git、Rust stable（含 rustfmt 和 clippy）及原生编译工具。Cargo 声明最低 Rust 版本为 1.85，但当前验收使用 stable；最低版本兼容性尚未独立验证。正式发行须记录实际 rustc、cargo、目标架构和运行器版本。

Debian/Ubuntu Linux 构建依赖：

```bash
sudo apt-get update
sudo apt-get install -y build-essential libasound2-dev pkg-config
git clone https://github.com/bruceblink/dual-macroquad.git
cd dual-macroquad
rustup toolchain install stable --profile minimal --component rustfmt --component clippy
cargo +stable build --locked --workspace --release
cargo +stable run --locked -p dual-client --release
```

Linux 直接运行 `./target/release/dual-client` 需要本机兼容的动态库、图形会话和音频环境；无图形会话不等同于可运行游戏。使用 `ldd target/release/dual-client` 检查缺少的动态库。请勿把 Linux 构建产物用于其他 OS 或架构。

macOS 需 Xcode Command Line Tools；Windows 原生 MSVC 构建需 Visual Studio C++ Build Tools 和 Windows SDK。M5-3A 已提供 [macOS Apple Silicon 开发包工具](MACOS_PACKAGING.md)，Linux 结构与 Apple Silicon 类型检查通过，未在实际 Mac 链接构建或验签。M5-4A 提供 [Windows x64 便携开发包工具](WINDOWS_PACKAGING.md)，PE/ZIP 结构及 MSVC 目标类型检查通过；当前两平台原生链接构建、实机、签名与安装验收仍未完成。不能将这些说明解释为平台支持承诺。

## 验证

```bash
cargo +stable fmt --all -- --check
cargo +stable clippy --locked --workspace --all-targets -- -D warnings
cargo +stable test --locked --workspace
cargo +stable build --locked --workspace --release
python3 scripts/check_release.py
```

Linux X11 虚拟窗口验收需要 Xvfb、Mesa GL、xdotool、xmessage、Python Pillow；音频验收还需要 PulseAudio 与 ALSA pulse 插件。按 [README](../README.md#验证) 执行对应的五套脚本，保留日志、断言和人工截图审核记录。虚拟 PCM 不代表物理设备验收。

## 发布产物安装与升级

目前无正式 Release。M5-1 提供本机 Linux x86_64 未签名开发包的构建、完整性验证和独立解包流程，详见 [原生开发包契约](PACKAGING.md) 与 [包内运行说明](NATIVE_RUN.md)。M5-2B 提供 [Ubuntu 22.04 隔离构建与独立运行专项](LINUX_BASELINE.md)，已通过该用户态的 ABI、双窗口、虚拟音频及 loopback 验收。不得将该开发包当作正式发行。以下为未来发行的验收与操作约定。

从 [GitHub Releases](https://github.com/bruceblink/dual-macroquad/releases) 选择实际验收过的 OS 和架构。依据 [Release 规范](RELEASE.md) 核验签名、SHA-256、Tag 对应提交与来源，再解包到独立版本目录，按该版本 Release notes 启动。不得使用未经签名或不匹配的产物；不得通过关闭系统安全机制绕过签名失败。

升级前退出游戏并保留旧版本。若启动、输入、音频或比赛流程出现回归，停止使用新版本，回退至上一已验收版本。客户端已持久化本地音量；升级或回退前关闭所有实例，备份配置文件。V1 格式的路径、复位和未知版本保护见 [设置规范](SETTINGS.md)。后续增加持久化数据时，发行说明必须包含迁移和备份策略。新项目不依赖旧 Java 仓库；不要修改或覆盖历史 Java 安装目录。

## 网络服务及镜像

本机开发 Relay 运行：

```bash
cargo run --locked -p dual-relay --release -- 127.0.0.1:4100
```

默认回环端口为 4100；可指定其他回环端口，0 由系统分配。启动时输出实际监听地址，Ctrl+C 退出。当前仅接受单场双连接，无 TLS、用户认证或公网部署能力，非回环监听将被拒绝。独立网络客户端 worker 已通过真实 TCP 测试，Macroquad 窗口已接入 Relay，并通过本机双窗口完整比赛、双方授权重置、再战、独立虚拟 PCM、超时及重新连接 smoke。启动两个游戏进程，分别按 5 进入联机；DUAL_RELAY_ADDR 默认为 127.0.0.1:4100。详见 [客户端规范](NET_CLIENT.md) 与 [Relay 传输规范](RELAY.md)。

复跑 TCP 验收：

```bash
cargo test --locked -p dual-relay
cargo test --locked -p dual-net-client
bash scripts/smoke-online-x11.sh /tmp/dual-online-smoke
bash scripts/smoke-online-x11.sh /tmp/dual-online-match --full-match
```

完整比赛验收使用两个独立 Xvfb display、同一回环 Relay 和两个独立 PulseAudio null sink；需要 parec、pactl 和 ALSA pulse 插件。它不是实体显示器、物理音频或跨平台验收。

OCI 镜像当前不适用。未来公网服务及镜像须独立验收 TLS、鉴权、健康检查、日志、镜像 digest、签名验证和回滚方法；不得将本机原型公开部署。
