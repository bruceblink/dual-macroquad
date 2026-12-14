# M5-1 原生开发包契约

## 范围

本契约描述 Linux x86_64 GNU ABI 原生开发包。macOS 和 Windows 原生开发包分别见 [MACOS_PACKAGING.md](MACOS_PACKAGING.md) 与 [WINDOWS_PACKAGING.md](WINDOWS_PACKAGING.md)。脚本从明确的 Git 提交构建，不创建正式 Tag、签名、GitHub Release、系统级安装程序或容器镜像。所有包标记为 development、publication_authorized=false、license_audit=pending。预发行和正式发行必须通过 RELEASE.md 中的独立门禁。M5-2B 已验证 Ubuntu 22.04 x86_64 用户态基线，其他 Linux 发行版、独立内核、其他架构、macOS App bundle 和 Windows 安装包仍需专项验收。

## 构建与校验

依赖 Python 3.12+、Git、Rust 工具链、原生编译依赖、binutils（readelf）、GNU libc。输出目录必须不存在，建议使用仓库之外的临时目录。

~~~bash
python3 -B scripts/package_native.py build --revision HEAD --out /tmp/dual-native-dev
python3 -B scripts/package_native.py verify /tmp/dual-native-dev
~~~

依赖已下载时可加 --offline。构建流程从指定 Git commit 取得 git archive，重建并核对完整 Git tree，再在独立临时目录从该快照执行锁文件约束的 Cargo Release 构建。显式目标为 x86_64-unknown-linux-gnu；非对应原生宿主拒绝。现有工作区或 target 中的未提交改动、旧可执行文件不作为构建输入。工具链、原生依赖和宿主仍影响产物；这不是容器化或完全可复现构建。

VERSION 使用 check_release.py 的单一 SemVer 核心及可选 prerelease 语法（不含 build metadata）；归档名保留完整版本。校验同时回读源码 workspace、Cargo.lock 与 CHANGELOG，拒绝改名伪装版本。输出文件以 dual-dev-vVERSION-SHA12-linux-x86_64-gnu 为共同前缀：一个二进制 tar.gz、一个 -source.tar.gz 以及 SHA256SUMS。二进制包内包含 bin/dual-client、bin/dual-relay（0755），LICENSE、RUN.md、BUILD.json、DEPENDENCIES.json（0644）。tar/gzip 固定成员顺序、权限和时间戳。源码包是对应 Git archive，不含第三方源码镜像。

BUILD.json schema 1 记录版本、完整 commit/tree、目标、工具链、Cargo.lock SHA-256、源码包 SHA-256、构建命令（临时 target-dir 不记录）、宿主 GNU libc、两二进制的直接 DT_NEEDED 库与 GLIBC 符号版本、每个有效载荷的哈希和大小。DEPENDENCIES.json 记录 Cargo 解析的该目标非 workspace 包名称、版本、来源及许可证元数据（包含构建/测试依赖，不能等同 SBOM 或完成许可证审核）。

verify 对两个归档的外部哈希、二进制包严格成员集合/类型/权限、内部哈希、ELF64 x86_64 头、源码 archive commit ID、重建 Git tree、Cargo.lock、LICENSE 与 RUN.md 一致性进行校验。当前 Git tree 仅支持普通文件和目录，遇到软链接或不支持的条目拒绝。归档校验只证明内部一致性和完整性；攻击者可替换全部哈希和元数据，不能替代可信签名或独立来源确认。不要对不可信归档执行解包或二进制运行。正式发行需重新评估完整对应源码及第三方许可证/通知义务。

## 解包与运行验收

校验成功后，将二进制包（不是 -source.tar.gz）解压到独立目录。运行包内 RUN.md 的说明。可以直接执行 bin/dual-client 和 bin/dual-relay，运行时不需要 Cargo 或 JVM。不要覆盖现有安装或执行特权安装。

使用实际解包二进制而非 Cargo target 执行完整双窗口测试：

~~~bash
DUAL_SMOKE_BIN_DIR=/absolute/path/to/extracted-bundle/bin \
  bash scripts/smoke-online-x11.sh /tmp/dual-native-smoke --full-match
~~~

该模式跳过 Cargo build，在独立输出目录启动包内程序；测试脚本仍来自仓库。记录实际动态库（可信本地文件可使用 ldd）、GLIBC 符号要求、双窗口及虚拟 PCM、退出与超时结果。宿主测试不能证明其他 Linux 分发版的最低 glibc 要求；动态加载的图形和音频库也需实际验证。

## CI 成本

现有单一 Ubuntu Job 的 Release 元数据步骤增加 12 项纯 Python/Git 合成归档回归；无网络依赖、无 Cargo 重编译。路径过滤仅增加实际打包脚本、测试、包内运行说明和 LICENSE。完整开发包构建、解包及虚拟窗口测试在专项验收执行，不作为每次 PR 的新增 Job。不改原有六个必要检查名称。

## M5-2A 审计与后续

[ABI 与第三方源码审计](NATIVE_AUDIT.md) 已实现，使用显式 ABI 上限重新读取实际 ELF，并归档原始锁定 registry 源码与通知候选。默认新宿主包曾不满足 GLIBC 2.35 上限；M5-2B 提供 [隔离构建和独立用户态运行](LINUX_BASELINE.md)，使用三个明确路径参数及 --offline，构建元数据增加 builder_baseline，实际旧环境包和双窗口验收通过。M5-2C 已建立 [许可证与对应源码证据](LICENSE_EVIDENCE.md)，仍有通知缺项及未完成审核，保持发行阻塞。M5-3A 已实现独立 macOS 原生开发包契约与结构测试；M5-3B 待原生 Mac 专项；M5-4A 已实现 Windows MSVC x64 便携 ZIP 契约及结构测试。两平台跨目标类型检查均通过，M5-3B/M5-4B 仍需实际原生链接与运行。平台签名、安装程序与发行授权保持独立，不将开发包直接发布。
