# 开发预览版本打包契约收敛 — 2026-12-14

## 基线与阻塞

PR #19 已合并至 d675ede28abaef32f73b6302c55199bc5ca79358，代码树 cf4e589e9448c0ff1d3ca28f5bf9915828fe5ac5 与原专项一致。[PR CI](https://github.com/bruceblink/dual-macroquad/actions/runs/49185976855) 与 [main CI](https://github.com/bruceblink/dual-macroquad/actions/runs/49188102984) 已通过。

并行版本准备 [PR #20](https://github.com/bruceblink/dual-macroquad/pull/20) 已合并。当前精确 main SHA f42c4de1ed869113ed1be70f36312803682cbfa0，tree f54ae343a951921cc67538b6511c12303bca0b58；[main CI 49215557045](https://github.com/bruceblink/dual-macroquad/actions/runs/49215557045) 全部门禁通过。六个 crate 与锁文件统一为 0.1.0-preview.1。版本检查器允许 prerelease，但三个打包工具的文件名表达式仍拒绝该版本，属于实际交付契约不一致。

## 实现与回归

- 单一版本语法：SemVer 数字核心与可选 prerelease，ASCII 字符、禁止纯数字标识前导零，不支持 build metadata。Linux/macOS/Windows 包名及版本检查共用同一语法。
- 三个校验器回读归档内明确列出的 workspace members、各 package version、Cargo.lock 与 CHANGELOG，拒绝只重命名包及重写元数据/散列的版本伪装。支持当前显式 member 列表及 workspace.package.version 继承，其他不支持的路径形式失败关闭。
- macOS CFBundleShortVersionString=0.1.0（数值核心），DualDevelopmentVersion=0.1.0-preview.1（完整预发行版本），CFBundleVersion=1（开发占位）；包名/BUILD.json 保留完整版本。普通三段式旧 plist 不改变。
- 隔离 Linux smoke 的私有 tmpfs 在降权前准备 root-owned sticky X11 socket 目录；双 Xvfb 串行等待 displayfd 就绪后再启动下一显示器。原输入、状态摘要、终局、PCM 和生命周期断言保持不变。
- 新增 4 项回归（含多个正负子例），总计 79 项 Python、180 项 Rust 测试通过。格式、严格 Clippy、锁定 Linux Release build、两组独立状态摘要及全部 smoke/CI 准备脚本语法通过。旧 0.1.0 的 M5-2C 实际开发包仍可用新 verifier 校验。macOS/Windows prerelease 合成归档往返与篡改版本负例通过；没有实际原生链接或验签结果。

## 真实 Linux 开发包专项

使用本切片工具从已经合并的版本准备提交 f42c4de1ed869113ed1be70f36312803682cbfa0 构建，不能将它称为本 PR 尚未合并提交的包。

包名：dual-dev-v0.1.0-preview.1-f42c4de1ed86-linux-x86_64-gnu.tar.gz。
二进制归档 SHA-256：5a7a65b55507775c5ec07d9a7575d4e115572f0a1e8c952ae4030dcdfb111c5a。
源码归档 SHA-256：db256c4d6c9c2e28f6d4add265dde5efd067f6be4b9ac18689b6e8b5a7649d98。
锁文件 SHA-256：d0f26fe5b1612ac104c7afee0794cdbdca6db74de5eea35f941c5d5dc6ddc7fb。

Ubuntu 22.04 独立构建用户态，Rust 1.99.1，两个 ELF 最高 GLIBC 符号版本 2.34；独立 2.35 ABI 审计通过。完整证据重新收集通过完整性校验，collect 预期退出 2：54 个锁定 registry 源码包、103 原始通知及 2 份 dasp 上游通知，quad-rand 0.2.3 仍有通知材料缺项。

独立 Ubuntu 22.04 运行 rootfs（无 Cargo/Rustc，共享宿主内核）第一次在 Xvfb 启动阶段中止，日志显示 X11 socket listener 冲突及 /tmp/.X11-unix 目录所有者错误，未执行比赛。修正私有目录和串行 readiness 后，以完全相同包 SHA 复跑通过：

- ldd 两二进制均无 not found；GLIBC 2.35。
- 终局帧 175、175、177，比分 1:0、2:0、3:0，两端摘要分别 64e88ad1c3569f0e、55d3f532e2d57237、79c38c466cc3f111 一致。
- 单边等待、双方重置、整场再战、配对超时、重新连接、重新移动及本地恢复通过。
- 六段独立虚拟 PCM 峰值均 23040。物理音频未验收。

原始证据：/tmp/dual-m6-preview-baseline-bundle、/tmp/dual-m6-preview-audit、/tmp/dual-m6-preview-source-evidence、/tmp/dual-m6-preview-runtime（失败）、/tmp/dual-m6-preview-runtime-retry（通过）。仓库归档 [专项日志](2026-12-14-preview-package-evidence.txt)。本次通过不证明所有虚拟环境启动问题均永久消除。

## 后续与发行边界

修复版合并后必须对新的精确 main SHA 独立执行 CI、重建候选包并验收。macOS/Windows 原生链接、验签/加载和运行专项仍待环境。许可证和完整对应源码审核未完成。PR #20 调整了预览可信签名表述，但 Release 规范中仍有签名 Tag/资产门禁；本切片不裁决或降低这些要求。未创建 Tag、签名、公开 Release 或安装包。普通 CI 仍仅一个 Linux Job。
