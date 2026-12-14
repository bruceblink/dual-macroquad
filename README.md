# Dual — Rust + Macroquad

独立的双人弓箭对战游戏。使用 Rust 与 Macroquad 实现客户端、确定性战斗规则和比赛运行时。后续只维护本项目。

历史 Java + Processing 实现位于 [bruceblink/Dual](https://github.com/bruceblink/Dual)，仅供学习研究。新项目不依赖旧仓库的源代码、JVM、Gradle 或 Java Relay。

## 快速开始

安装 Rust stable 工具链、Rustfmt、Clippy。Linux 需要原生音频开发依赖，Debian/Ubuntu 可安装 `libasound2-dev` 和 `pkg-config`。

从仓库根目录运行：

```bash
cargo run --locked -p dual-client --release
```

当前支持 AI 演示、三档人机难度、本地双人、开放场地、中央掩体场地、暂停、音量设置、回合报告与整场再战，以及本机回环联机原型。竞技场逻辑分辨率为 1280×720。

打开 MODES / TAB 或按 Tab 选择模式；START / Enter 确认；BACK / Escape 或 Tab 返回。1、2、3 为三档人机，4 为本地双人，M 为演示。C 切换场地，P 暂停，O 打开设置，R 重置或进入下一回合。玩家一使用 WASD 或方向键移动，鼠标瞄准，Z / 左键使用短弓，X / 右键蓄力长弓。玩家二使用 IJKL 移动，TFGH 瞄准，B / V 攻击。

按 O 打开设置后，音量支持静音、50% 和 100%；实际修改后保存到用户配置目录，重启恢复。本地联机继承该客户端的音量，不同步到对方。配置路径、异常行为、备份与复位见 [客户端音量设置](docs/SETTINGS.md)。

## 本机联机（开发原型）

启动 Relay：

~~~bash
cargo run --locked -p dual-relay --release -- 127.0.0.1:4100
~~~

在两个独立终端各启动一次游戏：

~~~bash
cargo run --locked -p dual-client --release
~~~

在两个客户端分别按 5，或在模式菜单选择 CONNECT ONLINE (LOCALHOST)。默认地址为 127.0.0.1:4100，可通过 DUAL_RELAY_ADDR 指定其他非零回环端口。双方均使用 WASD/方向键、鼠标、Z/X 或左右鼠标键控制 Relay 分配的玩家侧。联机中无本地暂停和单方重置；终局双方均按 R 申请下一回合或再战。Escape、Tab 或 LEAVE 返回原本地模式。配对等待与阶段超时由 Relay 限制，关闭后须显式重新连接。

Linux X11 环境下，两个真实游戏进程已通过本机回环联机完整三回合、双方重置、再战、配对超时及重新连接验收。两个独立虚拟 PCM 输出已验证。公网与跨平台实机尚未验收；不可用于公网部署。

## 实际运行界面

![含本机联机入口的模式选择](docs/acceptance/macroquad/2026-12-13-m44b-online-menu.png)

![本地双人中央掩体](docs/acceptance/macroquad/2026-12-12-local-cover.png)

![本机联机 Player 1 视图](docs/acceptance/macroquad/2026-12-13-m44b-online-p1.png)

![联机第三回合结算](docs/acceptance/macroquad/2026-12-13-m45-round3-p1.png)

这些截图来自 Linux X11 虚拟窗口的 Rust Release 客户端；不代表 macOS、Windows 实机或公网联机验收。

## 项目结构

- `crates/dual-client`：Macroquad 窗口、输入、比赛运行时、渲染与音频。
- `crates/dual-sim`：不依赖窗口、音频或网络的确定性规则层，提供完整规则状态 V1 摘要。
- `crates/dual-session`：规则会话、成对输入、帧身份、终局与重置边界；本地客户端已接入。
- `crates/dual-protocol`：历史固定帧协议，以及独立 V1 线上编解码、严格字段校验、有界输入配对与连接状态机。
- `crates/dual-relay`：Tokio TCP Relay 原型，仅本机回环、单场双连接。
- `crates/dual-net-client`：V1 独立网络客户端 worker，提供有界非阻塞命令及确认视图。
- `fixtures/replay`：冻结的历史回放数据；测试无需运行 Java。
- `scripts`：Linux X11 虚拟窗口和虚拟 PCM 验收工具。
- `docs`：开发路线、拆分来源和验收证据。

`dual-session` 不依赖壁钟或网络。Rust + Tokio `dual-relay` 与 `dual-net-client` 已通过本机回环双 worker TCP 规则同步及再战测试；Macroquad 窗口已接入 worker，并通过真实双窗口完整比赛、重置、再战、配对超时及断线恢复 smoke。公网联机与跨架构确定性仍未验收。

- [M3-3 会话契约](docs/SESSION.md)
- [M4-1 联机会话契约](docs/NETWORK_CONTRACT.md)
- [M4-2A 规则状态摘要规范](docs/STATE_DIGEST.md)
- [M4-3 Relay 传输及运行边界](docs/RELAY.md)
- [M4-4A 网络客户端 Worker 规范](docs/NET_CLIENT.md)
- [M4-5 双窗口完整比赛验收](docs/acceptance/macroquad/2026-12-13-m45.md)

## 验证

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --workspace --release
```

Linux 虚拟窗口复跑（需 Xvfb、Mesa GL、xdotool、xmessage、Python Pillow；音频脚本还需 PulseAudio 和 ALSA pulse 插件）：

```bash
bash scripts/smoke-input-x11.sh /tmp/dual-input-smoke
bash scripts/smoke-local-x11.sh /tmp/dual-local-smoke
bash scripts/smoke-lethal-x11.sh /tmp/dual-lethal-smoke
bash scripts/smoke-feedback-x11.sh /tmp/dual-feedback-smoke
bash scripts/smoke-online-x11.sh /tmp/dual-online-smoke
bash scripts/smoke-online-x11.sh /tmp/dual-online-match --full-match
```

输入、PCM 与双窗口联机 smoke 具有自动断言。反馈 smoke 额外验证静音持久化、客户端重启后仍静音及恢复声音；其他 smoke 禁用真实用户设置。完整联机模式校验双方终局帧、比分、状态摘要、重置授权、新会话身份和独立音频；脚本还需要 parec、pactl。窗口截图仍需人工检查。macOS、Windows 实机和物理音频仍需验收。

## Linux 原生开发包

M5-1 提供 Linux x86_64 原生开发包的构建与校验。它不是正式发行版。

~~~bash
python3 -B scripts/package_native.py build --revision HEAD --out /tmp/dual-native-dev
python3 -B scripts/package_native.py verify /tmp/dual-native-dev
~~~

输出包含客户端和 Relay 二进制包、精确 Git 源码包及 SHA-256 清单。仅从已校验的开发包独立解包运行；具体 ABI、使用说明与边界见 [原生开发包契约](docs/PACKAGING.md)。不承诺旧版 Linux 或其他平台兼容性。

M5-2A 新增 [Linux ABI 与第三方源码审计](docs/NATIVE_AUDIT.md)，对可信开发包重新核验 ELF 符号上限与锁定源码；默认新宿主构建的旧包曾因 GLIBC_2.43 未通过。M5-2B 的 [Ubuntu 22.04 ABI 基线](docs/LINUX_BASELINE.md) 已在独立旧用户态构建，两实际 ELF 最高 GLIBC 符号版本 2.34，并通过另一套 22.04 用户态完整联机/虚拟 PCM 验收。M5-2C 新增 [许可证与对应源码证据](docs/LICENSE_EVIDENCE.md)，已补充 dasp_sample 0.11.0 精确上游原始通知；quad-rand 0.2.3 通知缺项仍阻塞发行。许可证审核仍待完成。

## macOS Apple Silicon 开发包

M5-3A 已实现 [macOS 原生 App Bundle 契约](docs/MACOS_PACKAGING.md)，候选部署目标 macOS 13.0。在原生 Apple Silicon Mac 上使用：

~~~bash
SHA="$(git rev-parse HEAD)"
python3 -B scripts/package_macos.py build --revision "$SHA" --out /tmp/dual-macos-dev
python3 -B scripts/package_macos.py verify /tmp/dual-macos-dev --expected-revision "$SHA" --native
~~~

Linux 结构测试及 aarch64-apple-darwin 工作区类型检查已通过，尚未完成实际 Mac 链接构建、Apple 原生验签或启动。开发包使用本地 ad-hoc 签名，不是 Developer ID、公证或正式发行。

## Windows x64 便携开发包

M5-4A 已实现 [Windows MSVC x64 原生便携 ZIP 契约](docs/WINDOWS_PACKAGING.md)，候选 Windows 11 x64 首验。在原生 x64 Visual Studio Developer PowerShell 上使用：

~~~powershell
$sha = (git rev-parse HEAD).Trim()
$out = Join-Path $env:TEMP "dual-windows-dev"
python -B scripts/package_windows.py build --revision $sha --out $out
python -B scripts/package_windows.py verify $out --expected-revision $sha
~~~

Linux PE/ZIP 结构测试及 x86_64-pc-windows-msvc 工作区类型检查（含静态 CRT 策略）已通过。尚未完成真实 Windows MSVC 链接构建、系统加载或游戏启动；未授权正式发行。

## 版本与发行

当前为 `0.1.0-preview.1` 开发预览候选。三平台打包工具已统一支持完整预发行版本，实际 Linux 预览开发包及独立 Ubuntu 22.04 用户态复跑见 [专项验收](docs/acceptance/macroquad/2026-12-14-preview-package.md)。它只承诺 Linux CI、Linux 本机联机和跨目标结构检查覆盖范围，不承诺公网联机、macOS/Windows 原生运行、安装包、可信签名或容器镜像。正式发行仍以 [GitHub Releases](https://github.com/bruceblink/dual-macroquad/releases) 中经过验收的 Tag 和产物为准。

- [变更记录](CHANGELOG.md)
- [构建与部署手册](docs/DEPLOYMENT.md)
- [Release 规范与验收门禁](docs/RELEASE.md)
- [CI 执行与触发规范](docs/CI.md)

## 开发与来源

- [独立项目开发计划](docs/ROADMAP.md)
- [拆分来源及验收记录](docs/EXTRACTION.md)
- [历史游戏设计与研究资料](docs/history/)
- [历史 Macroquad 验收记录](docs/acceptance/macroquad/)

默认以 `main` 为开发基准。功能切片使用独立分支和 PR；通过 CI 后 Rebase 合并。新项目的玩法、协议、发行流程独立演进。历史文档仅保留来源，不是新项目的强制开发约束。

新仓库保留所有者创建时选择的 GNU Affero General Public License v3（见 [LICENSE](LICENSE)），当前 Cargo workspace 的 SPDX 元数据为 AGPL-3.0-only。历史提取提交保留当时的 MIT 元数据；第三方依赖仍遵循各自许可证。
