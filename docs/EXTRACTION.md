# 独立 Rust 项目拆分记录

- 来源仓库：[bruceblink/Dual](https://github.com/bruceblink/Dual)。
- 来源分支：feature/macroquad-migration。
- 原始验收提交：[`7f198100006d1ff50c2946a8b1aafe829b8ca258`](https://github.com/bruceblink/Dual/commit/7f198100006d1ff50c2946a8b1aafe829b8ca258)。
- 原始 Rust 子树：`894ab57911e5c9d25111bf3a15ef7b37cc8ed433`。
- 提取方式：在独立临时克隆中执行 `git subtree split --prefix=rust`，随后克隆提取分支并命名为 main。
- 提取提交：`eae69d361c91f02cc9d286c32b15ee986b9fd05f`。
- 提取树：`894ab57911e5c9d25111bf3a15ef7b37cc8ed433`，与来源子树完全一致。
- 保留 20 个 Rust 相关提交，提交 ID 因子树历史重写而变化。原仓库未修改。

独立项目保留 Cargo.lock、三个 Rust crate、全部冻结回放数据和四套窗口测试脚本。脚本路径已调整为仓库根目录；CI 改为 main 分支上的独立 Cargo workspace。旧 Java 源码、Gradle、Java Relay、JVM 发行流程与旧 Git 历史中的 Java 文件没有导入。历史研究文档及 Macroquad 验收记录作为只读证据副本保留，不引入构建依赖。

历史 M3-2 合并后 CI：[49045042415](https://github.com/bruceblink/Dual/actions/runs/49045042415)。M3-3 在拆分前尚未形成代码提交，将在新项目继续。

## 授权与发布边界

新仓库初始提交 9106b48d38b50d8c604689c9ee204f9d57a1acdf 已包含 GNU Affero General Public License v3，保留该 LICENSE 原始字节和初始提交。当前 Cargo 元数据对齐为 AGPL-3.0-only；历史 Rust 提取提交保留当时的 MIT 元数据。此操作不改变历史发布或第三方依赖的原有许可。

## GitHub 导入方式

Sprite 无 Git 推送凭证。通过授权的 GitHub Git 数据接口在新仓库初始提交之上重建 20 个线性 Rust 提交，保留原提取提交的顺序、文件内容和提交信息，并在提交说明中记录提取 SHA、作者及原始作者时间。GitHub 重建的提交 SHA 与作者/提交者元数据会不同；原始提取历史另在独立工作区保留。初始 LICENSE 和 .gitignore 在导入的每个历史树中保留。

## 独立构建验收

在独立目录 /workspace/dual-macroquad 从根目录执行 Rustfmt、严格 Clippy、锁文件约束工作区测试与 Release build，102 项测试通过（客户端 64、模拟器 30、协议 5、冻结 Java 回放 3）。四套 scripts/smoke-*-x11.sh 均从独立根目录执行成功；双人输入/焦点像素断言通过，正常 PCM 峰值 23040、静音峰值 0。无 JVM 或 Gradle 构建依赖。远端 CI 需独立确认。
