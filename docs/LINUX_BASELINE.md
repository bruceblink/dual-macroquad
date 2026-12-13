# M5-2B Ubuntu 22.04 原生 ABI 基线

## 已验证范围

Linux x86_64 GNU ABI，Ubuntu 22.04 用户态、GLIBC 2.35，Rust 1.99.1（commit 58cf8f9c35b355199727627d07ae34a4e2846d67）。这是专项开发包兼容基线，不是对所有 Linux 发行版的最低版本承诺，不是正式发行。

隔离构建使用旧系统的 GCC、binutils、libc6-dev 与 ALSA 开发库。禁止通过改写 ELF 符号版本、复制新版动态库或使用主机链接器伪造兼容性。构建和目标运行使用两个独立 rootfs，仍共享宿主 Linux 内核，不等同虚拟机、独立内核或物理设备验收。

## 准备可信的两个独立 rootfs

以下仅在有权限的、可丢弃的 Linux x86_64 专项环境执行；不要在系统根目录、日常系统或不可信 rootfs 使用特权命令。宿主需要 Python 3.12+、Git、sudo、unshare、mount、chroot、iproute2、binutils、Rustup 以及网络（仅准备阶段）。准备完成后，实际构建使用无外网的独立 network namespace。不要在常规 CI 执行。

官方基础包：

~~~bash
curl -fSL -o ubuntu-base-22.04.5-base-amd64.tar.gz \
  https://cdimage.ubuntu.com/ubuntu-base/releases/22.04/release/ubuntu-base-22.04.5-base-amd64.tar.gz
echo '242cd8898b33ea806ef5f13b1076ed7c76f9f989d18384452f7166692438ff1a  ubuntu-base-22.04.5-base-amd64.tar.gz' | sha256sum -c -
mkdir builder runtime
sudo tar --numeric-owner -xzf ubuntu-base-22.04.5-base-amd64.tar.gz -C builder
sudo tar --numeric-owner -xzf ubuntu-base-22.04.5-base-amd64.tar.gz -C runtime
~~~

分别在两个可信 rootfs 内通过 Ubuntu 官方签名 APT 仓库准备软件（jammy、jammy-updates、jammy-security）。使用独立 mount namespace 临时挂载 /dev 和 /proc，配置 DNS、CA、HTTPS APT 源及 policy-rc.d 禁止服务启动。不要关闭 APT 签名校验。APT 安全更新仍可变化；固定的是基础包、Ubuntu/GLIBC 基线与 Rust commit，而不是声称所有软件包永久位级可复现。实际包版本须随构建和运行证据归档。

- builder：gcc、libc6-dev、libasound2-dev、pkg-config、binutils；预建普通目录 /work、/opt/rust。无需将宿主 Rustup 或 Cargo 配置复制入根文件系统。
- runtime：libasound2、libasound2-plugins、libgcc-s1、libx11-6、libxi6、libxcursor1、libgl1、libgl1-mesa-dri、libglx-mesa0、xvfb、xdotool、python3-pil、pulseaudio、pulseaudio-utils、xauth；预建普通目录 /work；创建与宿主非 root UID/GID 一致的测试用户，其 home 为 /work/home。不安装 Rust、Cargo 或游戏构建依赖。

分别核对 /etc/os-release、getconf GNU_LIBC_VERSION 与 dpkg-query。rootfs 的来源、准备过程及身份由操作者独立核验。脚本不能从已展开的目录证明原始 tarball 的来源，BUILD.json 如实保留 base_origin_verified_by_tool=false。

## 构建和审计

从已经下载的 Rust 1.99.1 精确 toolchain 目录及对应已缓存 Cargo registry 构建；不复制 Cargo home 的凭据或用户配置。当前模式仅接受 --offline 及三个完整路径参数。工具检查实际 Rust commit/host、Ubuntu/GLIBC 和必要系统包；以调用者 UID/GID 执行 Cargo，rootfs 与工具链只读，独立工作目录和复制的 registry 可写。sudo 仅用于进入临时 namespace/chroot。它不是对不可信代码的安全沙箱。

~~~bash
SHA="$(git rev-parse HEAD)"
python3 -B scripts/package_native.py build --revision "$SHA" --offline \
  --linux-rootfs /absolute/path/builder \
  --rust-toolchain-dir /absolute/path/1.99.1-x86_64-unknown-linux-gnu \
  --cargo-registry-dir /absolute/path/registry \
  --out /tmp/dual-jammy-bundle
python3 -B scripts/audit_native.py /tmp/dual-jammy-bundle \
  --expected-revision "$SHA" --max-glibc 2.35 --out /tmp/dual-jammy-audit
~~~

构建包增加可选 builder_baseline 记录：实际系统信息、Rust commit、GCC、dpkg 包版本、网络隔离及基础包参考。旧开发包兼容路径保持不变。两个实际 ELF 的数字 GLIBC 符号上限必须不超过 2.35；未知或私有符号拒绝。审计独立重读 ELF，而不只信任元数据。未授权发布。

## 独立运行验收

~~~bash
bash scripts/smoke-linux-baseline.sh /absolute/path/runtime \
  /tmp/dual-jammy-bundle "$SHA" /tmp/dual-jammy-runtime-evidence
~~~

输出目录必须不存在且位于 rootfs 之外。脚本验证明确的包 revision 与开发包完整性，然后解包，在独立的只读 runtime rootfs 中以非 root 用户运行。仅开放该 network namespace 内的 loopback；两个 Xvfb、PulseAudio null sink 与实际 Relay/客户端都在其中运行，不从宿主挂载系统库或使用 Cargo。保留动态库检查、运行包版本、完整 smoke 日志和截图。

每次专项验收必须以该次包 SHA-256 和提交绑定。不能将另一提交或另一环境的通过结论自动转移。结果仅适用于实测 Ubuntu 22.04 x86_64 用户态、X11 虚拟图形及 PCM 和 loopback；未覆盖 Wayland、实体显示器或音频、其他 Linux 发行版、独立内核、跨架构确定性、公网或 macOS/Windows。

## CI 与发行边界

常规 CI 保持现有单 Ubuntu Job；仅增加 4 项纯 Python 基线事实/路径检查及 Bash 语法，不下载 rootfs，不执行 sudo 或虚拟窗口，不增加矩阵。CI 的通过不代替专项验收。许可证候选缺项、系统库和完整对应源码仍需审核，签名及 GitHub Release 门禁仍适用。
