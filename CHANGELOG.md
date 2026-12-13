# Changelog — Dual (Rust + Macroquad)

本文件仅记录独立 Rust 项目的变更。遵循 [Release 规范](docs/RELEASE.md)。正式发行或开发预览的状态，以对应 GitHub Release 为准。

## [Unreleased]

后续变更记录在此处。

## [0.1.0-preview.1] - 2026-12-13

这是首个开发预览版。它用于验证 Linux 构建、确定性规则、协议编解码、会话状态机和本地游戏流程。它不是稳定版本，不提供在线对战、安装包或跨平台支持承诺。

### Added

- 从历史 Java + Processing 项目独立提取 Rust + Macroquad workspace，包含 dual-client、dual-sim、dual-protocol 和 dual-session。
- 本地双人、三档人机、AI 演示、开放及中央掩体场地、比赛结算与再战、暂停和音量设置。
- 确定性规则、冻结回放、固定帧协议编解码及 Linux X11/虚拟 PCM 回归脚本。
- M4-1 联机会话契约及实现：V1 长度限定编解码、固定字节向量、双方侧分配、规范化输入、有界配对及显式帧提交。
- M4-2A 完整规则状态 V1 摘要：冻结规范、独立参考向量、隐藏状态敏感性及同环境双会话逐帧报告测试。
- M4-2B 传输无关 Relay 连接状态机：握手确认、配对与结果屏障、比分校验、双方重置授权、五秒阶段超时和断线；编码消息驱动双规则会话验收。\n- M4-3 本机回环 Tokio TCP Relay，以及 M4-4A 有界 V1 网络客户端工作线程。
- 新仓库独立 Rust CI、构建与部署手册、Release 门禁和版本一致性检查。

### Changed

- 统一客户端运行时、模态命令、固定步长调度、快照渲染和焦点输入隔离。
- 本地客户端经 dual-session 推进规则，只消费成功提交的帧事件；保持本地 AI 与比赛生命周期。
- 新仓库采用 AGPL-3.0-only Cargo 元数据；保留历史拆分证据，不依赖 JVM 或 Gradle。

### Known limitations

- Rust + Tokio Relay 传输、客户端联机适配与真实联机对战尚未完成；跨平台浮点位级一致性尚未验证。
- macOS、Windows 实机、物理音频、人工三档 AI、真实拦截/打断窗口时序仍待验收。
- 本预览只提供源码构建路径，没有已验收的安装包、容器镜像或在线服务。

[开发路线与验收边界](docs/ROADMAP.md) · [拆分来源](docs/EXTRACTION.md)
