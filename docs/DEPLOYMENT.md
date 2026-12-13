# Dual 构建与部署手册

## 适用范围

Dual 当前是 Rust + Macroquad 原生桌面游戏。仓库包含本地客户端、规则、协议和会话 crate，不包含独立网络服务、Web 部署或 OCI 镜像。无需 Java、Gradle 或 JVM。服务端部署须在 M4 实现后另行验收，不提前承诺 Docker、Kubernetes 或公网服务可用。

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

macOS 需 Xcode Command Line Tools；Windows 原生 MSVC 构建需 Visual Studio C++ Build Tools 和 Windows SDK。两者均使用相同 Cargo 命令（Windows 可执行文件为 dual-client.exe），但当前未完成实机、打包、签名和安装验收。不能将这些说明解释为平台支持承诺。

## 验证

```bash
cargo +stable fmt --all -- --check
cargo +stable clippy --locked --workspace --all-targets -- -D warnings
cargo +stable test --locked --workspace
cargo +stable build --locked --workspace --release
python3 scripts/check_release.py
```

Linux X11 虚拟窗口验收需要 Xvfb、Mesa GL、xdotool、xmessage、Python Pillow；音频验收还需要 PulseAudio 与 ALSA pulse 插件。按 [README](../README.md#验证) 执行四套脚本，保留日志、断言和人工截图审核记录。虚拟 PCM 不代表物理设备验收。

## 发布产物安装与升级

当前仅有 `0.1.0-preview.1` 开发预览。它没有安装包或平台签名，使用者应从对应 Tag 源码构建。以下发行产物步骤仍是未来版本的验收与操作约定。

从 [GitHub Releases](https://github.com/bruceblink/dual-macroquad/releases) 选择实际验收过的 OS 和架构。依据 [Release 规范](RELEASE.md) 核验签名、SHA-256、Tag 对应提交与来源，再解包到独立版本目录，按该版本 Release notes 启动。不得使用未经签名或不匹配的产物；不得通过关闭系统安全机制绕过签名失败。

升级前退出游戏并保留旧版本。若启动、输入、音频或比赛流程出现回归，停止使用新版本，回退至上一已验收版本。后续引入持久化数据时，发行说明必须包含迁移和备份策略。新项目不依赖旧 Java 仓库；不要修改或覆盖历史 Java 安装目录。

## 网络服务及镜像

当前不适用。未来若引入 Relay 和 OCI 镜像，必须记录协议版本、配置项、健康检查、端口、TLS、日志、镜像 digest、签名验证及回滚方法。镜像应按 digest 验收与部署；不得把未实现的服务标为可部署。
