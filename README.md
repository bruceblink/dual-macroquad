# Dual — Rust + Macroquad

独立的双人弓箭对战游戏。使用 Rust 与 Macroquad 实现客户端、确定性战斗规则和比赛运行时。后续只维护本项目。

历史 Java + Processing 实现位于 [bruceblink/Dual](https://github.com/bruceblink/Dual)，仅供学习研究。新项目不依赖旧仓库的源代码、JVM、Gradle 或 Java Relay。

## 快速开始

安装 Rust stable 工具链、Rustfmt、Clippy。Linux 需要原生音频开发依赖，Debian/Ubuntu 可安装 `libasound2-dev` 和 `pkg-config`。

从仓库根目录运行：

```bash
cargo run --locked -p dual-client --release
```

当前支持 AI 演示、三档人机难度、本地双人、开放场地、中央掩体场地、暂停、音量设置、回合报告与整场再战。竞技场逻辑分辨率为 1280×720。

打开 MODES / TAB 或按 Tab 选择模式；START / Enter 确认；BACK / Escape 或 Tab 返回。1、2、3 为三档人机，4 为本地双人，M 为演示。C 切换场地，P 暂停，O 打开设置，R 重置或进入下一回合。玩家一使用 WASD 或方向键移动，鼠标瞄准，Z / 左键使用短弓，X / 右键蓄力长弓。玩家二使用 IJKL 移动，TFGH 瞄准，B / V 攻击。

## 实际运行界面

![模式选择](docs/acceptance/macroquad/2026-12-12-mode-menu.png)

![本地双人中央掩体](docs/acceptance/macroquad/2026-12-12-local-cover.png)

这些截图来自已验收的 Rust Release 客户端。历史截图不是当前实机或联机验收证明。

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

`dual-session` 不依赖壁钟或网络。Rust + Tokio `dual-relay` 与 `dual-net-client` 已通过本机回环双 worker TCP 规则同步及再战测试；Macroquad 游戏窗口尚未接入网络，也未实现公网联机。

- [M3-3 会话契约](docs/SESSION.md)
- [M4-1 联机会话契约](docs/NETWORK_CONTRACT.md)
- [M4-2A 规则状态摘要规范](docs/STATE_DIGEST.md)
- [M4-3 Relay 传输及运行边界](docs/RELAY.md)
- [M4-4A 网络客户端 Worker 规范](docs/NET_CLIENT.md)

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
```

输入与 PCM 具有自动断言；窗口截图仍需人工检查。macOS、Windows 实机和物理音频仍需验收。

## 版本与发行

当前处于开发阶段。Cargo package 版本不代表已发布版本；正式发行以 [GitHub Releases](https://github.com/bruceblink/dual-macroquad/releases) 中经过验收的 Tag 和产物为准。当前仅提供源码构建路径，不承诺已经验收的 macOS、Windows 安装包或容器镜像。

- [变更记录](CHANGELOG.md)
- [构建与部署手册](docs/DEPLOYMENT.md)
- [Release 规范与验收门禁](docs/RELEASE.md)

## 开发与来源

- [独立项目开发计划](docs/ROADMAP.md)
- [拆分来源及验收记录](docs/EXTRACTION.md)
- [历史游戏设计与研究资料](docs/history/)
- [历史 Macroquad 验收记录](docs/acceptance/macroquad/)

默认以 `main` 为开发基准。功能切片使用独立分支和 PR；通过 CI 后 Rebase 合并。新项目的玩法、协议、发行流程独立演进。历史文档仅保留来源，不是新项目的强制开发约束。

新仓库保留所有者创建时选择的 GNU Affero General Public License v3（见 [LICENSE](LICENSE)），当前 Cargo workspace 的 SPDX 元数据为 AGPL-3.0-only。历史提取提交保留当时的 MIT 元数据；第三方依赖仍遵循各自许可证。
