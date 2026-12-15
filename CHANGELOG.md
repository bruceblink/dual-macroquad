# Changelog — Dual (Rust + Macroquad)

本文件仅记录独立 Rust 项目的变更。遵循 [Release 规范](docs/RELEASE.md)。正式发行或开发预览的状态，以对应 GitHub Release 为准。

## [Unreleased]

- 用项目内兼容层替换 registry quad-rand，补齐范围、并发、切片及本地依赖通知证据检查；发行审核仍待完成。

- 修复 0.1.0-preview.1 与三平台原生开发包版本语法不一致；统一版本及源码归档校验，保留 macOS 数字核心版本及完整 prerelease 身份；修复隔离 X11 初始化并完成实际 Linux 预览开发包专项。未授权发行。

- 客户端音量设置持久化：三档音量即时保存，重启恢复，联机继承；配置异常保留原件并回退，增加重启虚拟 PCM 与全套游戏回归。

## [0.1.0-preview.1] - 2026-12-14

这是首个开发预览版。它用于验证 Linux 构建、确定性规则、协议编解码、会话状态机、本机联机和跨目标构建检查。它不是稳定版本，不提供公网联机、macOS/Windows 原生运行或签名发行承诺。

### Added

- 从历史 Java + Processing 项目独立提取 Rust + Macroquad workspace，包含 dual-client、dual-sim、dual-protocol。
- 本地双人、三档人机、AI 演示、开放及中央掩体场地、比赛结算与再战、暂停和音量设置。
- 确定性规则、冻结回放、固定帧协议编解码及 Linux X11/虚拟 PCM 回归脚本。
- 新仓库独立 Rust CI、构建与部署手册、Release 门禁和版本一致性检查。
- 独立 dual-session crate：成对输入、帧身份、终局保护、显式重置和成功帧结果。
- M4-1 联机会话契约及实现：V1 长度限定编解码、固定字节向量、双方侧分配、规范化输入、有界配对及显式帧提交。

- M4-2A 完整规则状态 V1 摘要：冻结规范、独立参考向量、隐藏状态敏感性及同环境双会话逐帧报告测试。

- M4-2B 传输无关 Relay 连接状态机：握手确认、配对与结果屏障、比分校验、双方重置授权、五秒阶段超时和断线；编码消息驱动双规则会话验收。

- M4-3 Tokio TCP Relay：本机回环双连接、固定消息缓冲、限时交付、配对/输入/终局超时及资源回收；真实 TCP 测试驱动三回合与再战。

- M4-4A dual-net-client：独立网络 worker、握手与输入回显校验、完整帧/终局确认、双方重置、非阻塞有界窗口接口和取消；真实双 worker TCP 集成测试。

- M4-4B Macroquad 本机联机入口、非阻塞网络运行时、双方统一键鼠控制、已确认快照与事件、双方终局重置入口、断线界面和本地恢复；新增双 X11 窗口 smoke。

- M4-5 双窗口完整联机验收：三回合终局摘要、双方重置、再战、虚拟 PCM、超时和重新配对；扩展可复跑 X11 脚本及确认态生命周期日志。

- M5-1 Linux x86_64 原生开发包：从明确 Git commit 构建、源码树及哈希校验、原生 ABI/依赖元数据、独立解包验收；未授权发行。

- M5-2A 增加独立 ABI 上限检查、锁文件 registry 源码归档、许可证与通知候选提取和缺项报告；未授权发行。

- M5-2B 增加 Ubuntu 22.04/GLIBC 2.35 隔离构建及独立用户态运行验收；两个 ELF 最高 GLIBC 符号 2.34，实际三回合联机与虚拟 PCM 通过。未授权发行。

- M5-2C 归档精确上游源码与通知，验证 crate 原始文件和 Git tree；补充 dasp_sample 原始通知，保留 quad-rand 缺项及发行阻塞。

- M5-3A 实现原生 Apple Silicon App Bundle 构建契约、候选 macOS 13.0、Mach-O 与 plist 校验、源码和哈希归档、本地 ad-hoc 验签入口；原生 Mac 构建及运行待验收。

- M5-4A 实现 Windows MSVC x64 便携 ZIP 契约、PE32+ 和导入表校验、源码及哈希归档；Windows MSVC（含静态 CRT 策略）与 Apple Silicon 跨目标类型检查通过，原生链接及运行待验收。

### Changed

- 统一客户端运行时、模态命令、固定步长调度、快照渲染和焦点输入隔离。
- 本地客户端经 dual-session 推进规则，只消费成功提交的帧事件；保持本地 AI 与比赛生命周期。
- 新仓库采用 AGPL-3.0-only Cargo 元数据；保留历史拆分证据，不依赖 JVM 或 Gradle。

### Known limitations

- 公网传输、不同架构的浮点位级一致性及人工联机竞技体验尚未验收。
- macOS/Windows 实机、物理音频、人工三档 AI、真实拦截/打断窗口时序仍待验收。
- 本预览没有经过可信签名，不提供已验收的安装包、公网服务或容器镜像。

[开发路线与验收边界](docs/ROADMAP.md) · [拆分来源](docs/EXTRACTION.md)
