# Changelog — Dual (Rust + Macroquad)

本文件仅记录独立 Rust 项目的变更。遵循 [Release 规范](docs/RELEASE.md)。只有正式发行才构成已发布版本；版本准备 PR 可预先写入版本条目，但须在 GitHub Release 验收后才对外宣称发布完成。

## [Unreleased]

### Added

- 从历史 Java + Processing 项目独立提取 Rust + Macroquad workspace，包含 dual-client、dual-sim、dual-protocol。
- 本地双人、三档人机、AI 演示、开放及中央掩体场地、比赛结算与再战、暂停和音量设置。
- 确定性规则、冻结回放、固定帧协议编解码及 Linux X11/虚拟 PCM 回归脚本。
- 新仓库独立 Rust CI、构建与部署手册、Release 门禁和版本一致性检查。

### Changed

- 统一客户端运行时、模态命令、固定步长调度、快照渲染和焦点输入隔离。
- 新仓库采用 AGPL-3.0-only Cargo 元数据；保留历史拆分证据，不依赖 JVM 或 Gradle。

### Known limitations

- M3-3 会话边界、Rust + Tokio Relay、真实联机对战尚未完成。
- macOS/Windows 实机、物理音频、人工三档 AI、真实拦截/打断窗口时序仍待验收。
- 目前没有已发行的安装包或容器镜像。三个 crate 的 0.1.0 为开发版本，不是已发行版本。

[开发路线与验收边界](docs/ROADMAP.md) · [拆分来源](docs/EXTRACTION.md)
