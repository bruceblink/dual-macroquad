# Rust CI 执行与触发规范

## 范围

仅保留一项 Ubuntu Rust job。PR（目标 main）与 main push 分别验收，保留手动触发；不增加 Tag、定时或其他分支触发。合并前 PR CI 不替代合并后的精确 main SHA CI。

触发变更：crates 下非 Markdown 文件（含构建资产及清单）、冻结回放非 Markdown 文件、在线摘要参考脚本、CI 准备脚本、Release 检查脚本及 X11 smoke 脚本、Cargo 清单/锁文件/配置、Rust 工具链、CHANGELOG 和 CI 工作流。README、普通 docs、截图及其他不参与验收的 scripts/fixtures 文件不会单独触发。M5-1 的打包脚本与回归测试、包内运行说明 docs/NATIVE_RUN.md、LICENSE 是实际产物输入，明确列为例外。新增构建/测试依赖若位于现有触发范围之外（包括编译期引用的 Markdown），必须同步调整两个事件的路径过滤。CHANGELOG 是发行元数据例外，仍须触发 CI。

## 执行优化

- Checkout 固定至 [actions/checkout v7.0.1](https://github.com/actions/checkout/releases/tag/v7.0.1) 精确 commit `3d3c42e5aac5ba805825da76410c181273ba90b1`。此版本声明 Node.js 24，保留 persist-credentials=false；仅使用现有 push、pull_request 和 workflow_dispatch，不启用不安全 fork checkout，不改变 Job 或门禁。

- 合并两个环境准备步骤，复用预装 stable、Rustfmt、Clippy 与原生音频依赖。缺少时才安装；仅缺少原生依赖时刷新 APT 索引，然后执行一次安装；依赖齐全时不调用 APT。
- 显式统一 stable 工具链，记录实际版本。单一 job 内继续复用 Cargo 构建目录。关闭 checkout 凭证持久化；10 分钟 job 超时限制失控执行。
- 同一 ref 的旧运行继续取消。不引入额外平台矩阵、常驻任务或缓存上传；当前运行较短，尚无缓存净收益证据。

## 验收门禁

保留原有六个具名步骤：Release 元数据与回归、Rustfmt、严格 Clippy、工作区测试与冻结回放及摘要向量、Smoke 脚本语法、原生 Release 构建。Release 规范中的精确步骤检查不变。不使用 continue-on-error 或跳过必需步骤。Release 元数据步骤新增纯 Python/Git 的 12 项原生包回归；M5-2A 再增加 11 项纯 Python ABI 与 registry 归档回归；路径过滤只增加两个审计脚本。M5-2B 再增加 4 项纯 Python 基线事实/路径回归与隔离运行脚本语法检查，仅列入三个实际输入脚本。M5-2C 再增加 10 项纯 Python/本地 Git 对应源码证据测试，仅增加两个确切脚本触发路径；M5-3A 增加 15 项纯 Python/Git macOS 结构测试，仅增加两个打包脚本和包内运行说明三个实际输入路径；M5-4A 增加 15 项纯 Python/Git Windows PE/ZIP 结构测试与三个精确打包输入路径；跨目标 Rust 类型检查、完整 Windows/macOS 原生构建/运行、完整打包、第三方归档审计、上游获取、Ubuntu 22.04 隔离构建与解包 smoke 专项执行，不增加常规 Job、矩阵、缓存或产物上传。

预发行版本契约修复增加四项 Python 回归（含多个正负子例），保留既有步骤及触发范围，不增加 Job。

本地 quad-rand 兼容层纳入两个事件的 vendor 路径过滤，并在原有格式、严格 Clippy、测试步骤中独立验收，不增加 Job。

设置持久化测试纳入既有 Rust 工作区测试，不增加触发路径或 Job。专项 smoke 使用独立设置目录或显式禁用持久化，不读写真实用户配置。

M5-3B 原生窗口启动 smoke 增加 10 项跨主机 Python 回归，以及三个精确触发路径。Ubuntu CI 不启动 macOS 应用、不编译 Swift；实际 WindowServer 专项独立执行，不新增 Job。

本地开发仍须按 ROADMAP 执行相关窗口/PCM smoke；CI 的语法检查不替代图形验收。不要因为文档提交未触发 CI 而把它标记为已通过 CI。

## 优化基线与测量

2026-12-13，合并后主线 CI [49100815360](https://github.com/bruceblink/dual-macroquad/actions/runs/49100815360)（job 151038274177）实测总耗时 61 秒。原生依赖安装 7 秒，Rust 工具链安装 1 秒，Clippy 12 秒，测试 18 秒，Release 构建 17 秒。该 runner 的 pkg-config 与 stable 已预装，libasound2-dev 缺失，因此必须补装 ALSA 开发包。优化后仍须记录实际运行时间，不能保证每次节省相同时间。当前优化优先减少不必要的整次 CI 触发，而非取消编译/测试门禁。

初版优化的 PR CI [49101591885](https://github.com/bruceblink/dual-macroquad/actions/runs/49101591885) 用时 58 秒（准备 11 秒），合并后 CI [49101927553](https://github.com/bruceblink/dual-macroquad/actions/runs/49101927553) 用时 67 秒（准备 12 秒），均通过。两次运行均因预装 APT 索引指向过期的 libasound2-dev 版本而遇到 404，刷新索引后才安装成功。故取消先尝试旧索引的路径，改为缺包时先刷新再安装。三个不同 Runner/运行的耗时不能证明持续编译提速；主要收益是按路径避免不必要的 Job。此修订与 M4-4B 功能一并验收，以免为单独的准备脚本修订新增两次 CI。
