# Dual 独立项目开发计划

## 当前基准

项目：bruceblink/dual-macroquad，默认开发分支 main。旧 bruceblink/Dual 仅供学习研究，不再开发新功能。独立项目不要求长期保持 Java 兼容性；冻结回放继续用于检测非预期规则变化，计划中的玩法变更须更新相应版本及证据。

## 开发阶段

- M1：Rust 工程基础设施已验收；新仓库独立 Rust CI 已通过（[49049927532](https://github.com/bruceblink/dual-macroquad/actions/runs/49049927532)，提交 `a626a55a96804421bc4cf6410f5a8347e64f61cf`）。
- M2：演示、人机、本地双人、比赛流程、战斗与音频反馈核心功能完成。实机、人工三档人机、物理音频、真实拦截/打断时序仍待验收。
- M3-1：固定步长、视口与快照渲染已验收。
- M3-2：统一客户端运行时与模态命令已验收。
- M3-3：独立 dual-session crate 与本地客户端集成已实现；帧身份、成对输入、终局/重置约束及规则时钟边界通过本地验收，详见 [会话契约](SESSION.md) 与 [M3-3 验收记录](acceptance/macroquad/2026-12-13-m33.md)。主线远端 CI [49053577873](https://github.com/bruceblink/dual-macroquad/actions/runs/49053577873) 已通过。
- M4：设计并实现 Rust 联机协议及 Tokio Relay、客户端联机大厅、对战同步、结算、再战、超时与断线。M4-1 V1 联机会话契约、协议编解码、Golden vectors 与有界输入配对已实现，详见 [NETWORK_CONTRACT.md](NETWORK_CONTRACT.md) 和 [M4-1 验收记录](acceptance/macroquad/2026-12-13-m41.md)。M4-2A 完整规则状态 V1 摘要已实现，详见 [STATE_DIGEST.md](STATE_DIGEST.md) 与 [M4-2A 验收](acceptance/macroquad/2026-12-13-m42a.md)。M4-2B 已实现传输无关连接状态机，通过握手、双方报告、重置授权、超时、断线及内存集成验收，详见 [M4-2B 验收记录](acceptance/macroquad/2026-12-13-m42b.md)。M4-3 Tokio Relay 本机回环传输已实现并通过本地真实 TCP 测试，详见 [Relay 传输规范](RELAY.md) 与 [验收记录](acceptance/macroquad/2026-12-13-m43.md)。M4-4A 独立网络 worker 已实现并通过真实双 worker TCP 验收，详见 [客户端规范](NET_CLIENT.md) 与 [验收记录](acceptance/macroquad/2026-12-13-m44a.md)。M4-4B Macroquad 联机入口与运行时已实现，真实双 X11 窗口连接、双侧移动同步、退出断线及本地恢复已通过，详见 [M4-4B 验收记录](acceptance/macroquad/2026-12-13-m44b.md)。M4-5 完成 Linux X11 本机回环完整双窗口比赛、结算、双方重置、再战、独立虚拟 PCM、配对超时与重新连接的本地验收，详见 [M4-5 验收记录](acceptance/macroquad/2026-12-13-m45.md)。公网、多场和跨架构确定性不属于已验收范围。旧协议作为参考，不把未编号的历史输入帧当作锁步协议。
- M5：macOS、Windows、Linux 原生构建、安装包和发行验收，不依赖 JVM。M5-1 实现 Linux x86_64 原生开发包契约、源码树身份、归档校验与专项解包验收，详见 [PACKAGING.md](PACKAGING.md)。M5-2A 已实现 [ABI 与第三方源码审计](NATIVE_AUDIT.md)，默认新宿主包曾未通过候选 GLIBC 2.35 上限；M5-2B 完成 [Ubuntu 22.04 构建与独立用户态运行](LINUX_BASELINE.md)，两个 ELF 符号上限通过且完整双窗口专项通过。M5-2C 实现 [许可证与对应源码证据](LICENSE_EVIDENCE.md)，历史已知通知缺项由两项缩减为一项（quad-rand）；当前用项目内兼容实现替代 registry quad-rand，完整来源、通知及对应源码审核未完成并保持发行阻塞。M5-3A 已实现 [macOS App Bundle 契约](MACOS_PACKAGING.md) 与 Linux 结构测试，M5-3B Apple Silicon 原生构建、ad-hoc 签名与结构复核已通过，见 [部分验收记录](acceptance/macroquad/2026-12-15-m53b-build.md)；窗口启动专项已提供 [可复跑烟测工具](acceptance/macroquad/2026-12-15-m53b-window-smoke.md)，当前 WindowServer 不可用，实际图形、物理音频与双窗口运行专项待验收；M5-4A 已实现 [Windows MSVC x64 便携开发包](WINDOWS_PACKAGING.md)，PE/ZIP 结构及目标类型检查通过，M5-4B 待原生 Windows 链接构建与运行专项；各平台须单独验收和审计，不以平台开发替代发行审核。
- M6：独立项目首个稳定版本、完整发布证据及长期维护。稳定发行须完成 M2 剩余实机验收、M3–M5 目标及 [Release 门禁](RELEASE.md)。允许更早发布明确限制范围的开发预览，但须单独确定目标版本与支持平台，并满足对应门禁。无需修改或删除历史 Java 仓库。

## 当前发布状态

截至 2026-12-14，六个 workspace crate 的版本准备目标为 `0.1.0-preview.1`。本版本作为开发预览发布候选，覆盖 Linux CI、Linux 本机联机、跨目标结构检查及现有本地游戏证据；不宣称公网联机、macOS/Windows 原生运行、可信签名或稳定支持。M5-4A 已合并，M5-3B、M5-4B 原生专项和许可证审核仍是发行边界。版本准备 PR #20 已合并，精确主线 CI [49215557045](https://github.com/bruceblink/dual-macroquad/actions/runs/49215557045) 通过。预发行打包契约修复及实际 Linux 开发包专项见 [记录](acceptance/macroquad/2026-12-14-preview-package.md)；[PR #21](https://github.com/bruceblink/dual-macroquad/pull/21) 已合并，PR CI [49302233974](https://github.com/bruceblink/dual-macroquad/actions/runs/49302233974) 与主线 CI [49314642454](https://github.com/bruceblink/dual-macroquad/actions/runs/49314642454) 通过。M6 预览体验收敛：本地音量持久化与 [重启 PCM/全游戏回归](acceptance/macroquad/2026-12-14-client-settings.md) 本地验收完成，新 PR 与合并后 CI 须独立确认。后续完善操作提示及实机验收；发行门禁不变。发布治理不替代功能阶段验收。

- [变更记录](../CHANGELOG.md) 使用 Unreleased 记录尚未发行的变更。
- [构建与部署手册](DEPLOYMENT.md) 说明当前可构建目标及尚未验收的平台。
- [Release 规范](RELEASE.md) 定义版本准备、CI、签名、产物及发行验收。

## 工程门禁

CI 触发与准备遵循 [CI 规范](CI.md)。

每一功能切片须通过 Rustfmt、严格 Clippy、锁文件约束的工作区测试与 Release 构建。涉及 UI、输入和音频的切片执行对应窗口或 PCM 复跑。对未覆盖的设备和平台明确标记待验收。禁止因拆分而丢失历史规则证据。

历史迁移文档保存在 docs/history；历史验收记录保存在 docs/acceptance/macroquad。两者仅供研究及追溯。历史记录中的 rust/ 前缀、旧仓库分支及 CI 链接描述当时的环境；新项目使用根目录 Cargo workspace 与 scripts/。
