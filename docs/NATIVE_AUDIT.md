# M5-2A Linux ABI 与第三方源码审计

## 目的和范围

M5-1 开发包只证明在当前宿主构建、解包和运行。M5-2A 添加独立、可失败的兼容性审计与第三方源码证据归档，不修改游戏规则、Rust 依赖或发布版本。

本轮选定 GLIBC 2.35 作为候选兼容目标，而不是已验收的最低系统版本。任何符号版本高于显式上限或非数字/私有 GLIBC 符号均使门禁失败。通过符号上限也不能证明目标系统的动态加载、图形、音频、CPU 或系统调用兼容性，必须另行在独立目标环境运行。

## 运行

Python 3.12+、Git、Cargo、binutils/readelf；仅处理可信的本地开发包及对应锁定源码。调用者提供独立核对的完整 Git commit SHA。需要已经下载该目标所需的 Cargo registry archive；不下载或更新依赖。

~~~bash
python3 -B scripts/package_native.py build --revision HEAD --out /tmp/dual-native-dev
SHA="$(git rev-parse HEAD)"
python3 -B scripts/audit_native.py /tmp/dual-native-dev \
    --expected-revision "$SHA" --max-glibc 2.35 --out /tmp/dual-native-audit
~~~

输出目录必须不存在。审计先验证 M5-1 包内外校验、源码身份及预期 revision，然后对两个实际 ELF 二进制重新运行 readelf，要求 ABI 与 BUILD.json 一致。以数值元组比较 GLIBC 版本，不用字符串排序比较。退出码 0 仅表示 ABI 符号上限通过；2 表示上限失败且完整报告已保留；1 表示输入、完整性或审计过程失败。任何退出码都不表示正式发行授权。

## 第三方来源与通知证据

对包内精确源码快照执行 Cargo metadata --locked --offline --filter-platform，要求解析结果与二进制包内 DEPENDENCIES.json 一致。对于 crates.io 依赖，从 Cargo cache 读取原始 .crate 文件并核对 Cargo.lock 的 SHA-256，不把已解压的缓存目录视为可信原件。不支持的源码类型、缺少校验值、缓存缺失、哈希不符、非法归档路径或非普通文件导致审计失败。

输出：

- AUDIT.json：包、commit/tree、锁文件和归档哈希，实际 ABI、目标上限、失败项、全部依赖源码记录及审查状态。
- registry/：逐个保留锁定校验通过的原始 .crate 文件。
- notices/：从上述原始归档按原相对路径复制许可证、版权、NOTICE、OFL 等候选文件，记录 SHA-256 和大小。包括嵌套素材目录和明确声明的 license_file。

没有候选文件、缺少许可证声明或声明文件不可找到时明确记录缺项。许可证字段及候选文件名不是法律结论；每个依赖仍为 review=pending。Cargo 解析集含构建与测试依赖；未完成运行时系统库、素材、内联版权声明及完整对应源码义务评估。因此即使素材文件齐全也不能宣布许可证合规完成。不能自行补造上游版权声明。target_runtime_verified=false、license_audit=pending、publication_authorized=false 始终保持。

## 后续门禁

M5-2B 已使用 [Ubuntu 22.04 用户态基线](LINUX_BASELINE.md) 构建，独立审计确认两个 ELF 最高 GLIBC 符号版本 2.34，并在另一套 Ubuntu 22.04 用户态完成完整双窗口、虚拟 PCM 和 loopback smoke。审计输出本身仍不宣称目标运行已验证；运行证据另行绑定包。不得通过修改 ELF 版本字符串或绕过 ABI 检查制造兼容性。M5-2C 提供 [精确上游通知与源码证据收集](LICENSE_EVIDENCE.md)，已补充 dasp_sample 0.11.0 的上游原始通知；quad-rand 0.2.3 缺项和完整对应源码审核仍阻塞发行。平台开发包可独立实现，但不得跳过发行门禁。

CI 只在既有 Release 元数据步骤运行 11 项合成归档/ABI 回归测试；不增加常规 Job、矩阵、完整打包或产物上传。
