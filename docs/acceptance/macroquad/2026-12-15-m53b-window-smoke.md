# M5-3B macOS 窗口启动烟测工具验收（桌面环境阻塞）

日期：2026-12-15。实际宿主 macOS 27.2.1、Apple Silicon arm64、SDK 27.2。

## 工具与回归

- `scripts/smoke_macos.py`：复制并冻结开发包归档，验证精确提交、源码树、归档校验值和原生 ad-hoc 签名；复核实际执行的 App Bundle。
- `scripts/macos_window_probe.swift`：仅返回所启动 PID 的可见普通窗口编号和尺寸。不采集屏幕像素、其他应用窗口名称，不发送键鼠事件，不申请隐私权限。
- 10 项独立 Python 回归覆盖窗口元数据、持续观察、窗口消失、进程提前退出、桌面不可用、配置隔离、清理和输出保护。
- 通过条件：直接启动已验证包内 dual-client 进程，并持续至少一秒观察到同一可见普通窗口。工具仅停止由自己启动的进程。它不认定窗口绘制内容、真实分辨率、Finder/open -n、输入、物理音频或网络对局已验收。

## 实际运行

被测开发包源码提交：`cc7835c5dd1d0a150b69ae7c8ef17f57796e35e8`，tree：`35382eb057d22e493fe876c236663bfd68c4f306`。

- 二进制归档 SHA-256：`9bfed46beb0a594af5da5be97f94fa396e051c09bc592716d0a7e53d152f50d7`。
- 源码归档 SHA-256：`062354e1c317cb0ccd1bfc3df1c2e59fee19f3af0fb90f39d98a8bb4902d6f3d`。
- 精确归档、原生签名、实际待执行 App 复核成功。Swift 探针编译成功。
- 探针预检返回 WindowServer unavailable；工具退出码 2，报告 status=blocked、client_started=false、window=null。未尝试启动游戏或更改系统隐私权限。

## 剩余门禁

实际 Mac 图形桌面中复跑工具，并按 [MACOS_PACKAGING.md](../../MACOS_PACKAGING.md) 继续 Finder/open -n、窗口缩放、高 DPI、模式菜单、键鼠、失焦、实际音频及双窗口联网验收。此记录不是窗口启动通过证据；不改变完整运行、签名、公证、许可证审核和正式发行门禁 (publication_authorized=false)。
