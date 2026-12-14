# 客户端音量设置持久化 — 2026-12-14

## 基线与范围

[PR #21](https://github.com/bruceblink/dual-macroquad/pull/21) 通过 [PR CI 49302233974](https://github.com/bruceblink/dual-macroquad/actions/runs/49302233974) 并 Rebase 合并。精确主线 SHA 5d73c52ce78da3253d3b2485c45df711c22b4265，tree 7059fa53c3fa6069b812d3750aecedb35a87ef8a；[合并后主线 CI 49314642454](https://github.com/bruceblink/dual-macroquad/actions/runs/49314642454) 通过。

本切片选择补齐游戏音量用户体验，不修改 V1 wire format、确定性规则、依赖或当前 0.1.0-preview.1 版本。新增 std-only 设置存储，按系统用户配置目录解析，明确覆盖路径及禁用方式。仅在实际音量变化时保存；保留既有三档、快捷键和联机继承行为。格式及异常边界见 [设置规范](../../SETTINGS.md)。

## 实际游戏复跑

环境：Sprite Linux x86_64、Rust 1.99.1、Xvfb/Mesa、PulseAudio null sink、44100 Hz 双声道 s16le；测试独立配置目录，不使用真实用户设置。

使用真实客户端 Release 二进制执行 smoke-feedback-x11.sh。通过游戏设置保存 volume=0，确认原文件内容，录制静音；终止客户端而不依赖正常退出，重新启动读取同一文件，再录音；在第二个客户端进程恢复 100% 并录音。实际 PCM：

- 初始音量：293198 样本，peak=23040，RMS=2832.82。
- 静音：233680 样本，peak=0，RMS=0。
- 重启后静音：233672 样本，peak=0，RMS=0。
- 恢复音量：233682 样本，peak=23040，RMS=3173.13。

两个保存的配置文件分别为 volume=0 和 volume=100；人工复核两个设置截图，显示 Muted 与 100%。该断言证明虚拟音频控制行为，不能证明物理设备音质或延迟。

- [重启后的静音设置](2026-12-14-settings-restarted-muted.png)
- [恢复音量](2026-12-14-settings-restored-active.png)
- [原始验收日志摘要](2026-12-14-client-settings-evidence.txt)

原四套 smoke 均复跑（本地输入、比赛流程、致命命中、反馈扩展）；输入脚本首次通过并断言并发移动、失焦及恢复，人工检查模式菜单、本地暂停、第三回合、再战和致命命中前后截图。完整联机 smoke 使用禁用持久化的独立进程，确认比分 1:0、2:0、3:0，终局帧 178、181、180，双方摘要分别 f4da891d6e8e11d7、7988e40a2adbd41a、5261b6859f03e410；双方重置、再战、配对超时、重新连接、六段独立虚拟 PCM（peak=23040）及返回本地通过。该联机测试不宣称使用真实用户已保存的音量；联机继承另由运行时测试证明。

原始截图/录音/日志保存在专项环境 /tmp/dual-settings-feedback、/tmp/dual-settings-input、/tmp/dual-settings-local、/tmp/dual-settings-lethal、/tmp/dual-settings-online。仓库仅归档必要截图、日志和规范。首次开发时新增测试有所有权编译错误及 Clippy write_with_newline 检查失败，修正后最终门禁通过。在线 smoke 出现 Pillow getdata 弃用警告，不影响本次断言，尚未修改该历史接口。

## 工程门禁

190 项 Rust 工作区测试通过（10 新增，客户端 81）；79 项 Python 回归；Rustfmt、严格 Clippy、锁定 Linux Release 构建、两组独立摘要参考向量及全部 smoke/CI 准备脚本语法通过。macOS aarch64-apple-darwin 及 Windows x86_64-pc-windows-msvc 全工作区 all-targets 锁定离线 cargo check 通过（含测试代码），未执行实际平台测试。常规 CI 保留原单一 Linux Job 及触发范围。

配置写入只在用户实际改变音量时同步执行；未测慢速磁盘的尾延迟，不承诺断电后的目录元数据耐久。macOS/Windows 原生运行、实际文件替换、实体设备及完整许可证审查仍待验收。本轮未构建新发行包、创建 Tag 或 Release；后续以新主线 commit 重新验收发行候选。
