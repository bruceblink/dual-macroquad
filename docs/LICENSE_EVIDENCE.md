# M5-2C 第三方许可证与对应源码证据

## 范围及状态

本工具收集可追溯的许可证通知和对应源码候选材料，不执行法律审核或授权发布。原始 Cargo.lock 与 .crate 是依赖身份依据；上游仓库必须定位到 .cargo_vcs_info.json 对应的精确提交。不能用仓库默认分支或其他版本的许可证补齐历史版本缺项。

M5-2C 对两个已知缺项建立显式映射：包名、版本、registry SHA-256、上游仓库、commit、tree、原始子目录。任何映射或源码不一致必须失败；更新依赖后须独立审查映射，不自动套用历史结论。

## 收集与复核

要求 Python 3.12+、Git、Cargo、binutils、已锁定并缓存的 registry 源码、可信的本地开发包。先准备精确上游 Git 对象（仅此准备阶段需网络）：

~~~bash
mkdir -p /tmp/dual-upstream/dasp_sample-0.11.0 /tmp/dual-upstream/quad-rand-0.2.3
git -C /tmp/dual-upstream/dasp_sample-0.11.0 init
git -C /tmp/dual-upstream/dasp_sample-0.11.0 fetch --depth=1 --no-tags \
  https://github.com/RustAudio/dasp.git 97c3bb9b2363c0b46ac1633858bf1054fd02a980
git -C /tmp/dual-upstream/quad-rand-0.2.3 init
git -C /tmp/dual-upstream/quad-rand-0.2.3 fetch --depth=1 --no-tags \
  https://github.com/not-fl3/quad-rand.git e110e57ea050a48c6a04d821fa3963c3b6d0f9d0
~~~

使用已验证的开发包，独立核对其完整 commit SHA 和二进制归档 SHA-256，设置以下变量。路径与 SHA 均须指向真实包，不能照搬其他包的证据。

~~~bash
python3 -B scripts/license_evidence.py collect "$BUNDLE_DIR" \
  --upstream-dir /tmp/dual-upstream --expected-revision "$SHA" \
  --max-glibc 2.35 --out /tmp/dual-source-evidence
python3 -B scripts/license_evidence.py verify /tmp/dual-source-evidence \
  --expected-revision "$SHA" --binary-sha256 "$BINARY_SHA256"
~~~

collect 重新执行 M5-2A 审计，校验原始锁定 registry 归档；复制精确项目源码包；对已知缺项从本地 Git 对象产生上游完整源码归档、重建 Git tree，核对 Cargo VCS 元数据和原始源码内容。Cargo.toml.orig 与上游 Cargo.toml 对照；Cargo 生成的规范化清单及 VCS 元数据单列，原归档仍完整保留。不存在于上游的 crate Cargo.lock 单独列为生成文件，不取代本项目锁文件。拒绝不匹配的源文件、锁校验值和上游树。

输出包括 AUDIT.json、原始 registry/、通知候选 notices/、精确 project/ 源码包、补充 upstream/ 源码与通知，以及 EVIDENCE.json（关联目标 commit/tree、包哈希、缺项及全部证据文件 SHA-256/大小）。verify 核对独立输入的提交与包哈希、待审状态及全部证据文件集合和哈希；不接受符号链接、额外文件、丢失文件或哈希不一致。EVIDENCE.json 本身不在自引用清单内；该工具是本地完整性校验，不是可信签名或防止攻击者同时替换报告和文件的认证机制。

collect 返回 0 表示本次 ABI 与已知候选材料缺项检查通过；2 表示仍有 ABI 或通知缺项（报告保留）；1 表示输入、校验或收集失败。verify 返回 0 仅表示证据集合完整，包括仍有阻塞的集合。任何退出码均不授权发布。

## 真实缺项

- dasp_sample 0.11.0：在精确上游 commit 的仓库根目录找回原始 LICENSE-MIT 和 LICENSE-APACHE；7 个原始源码/清单文件逐字节匹配。LICENSE-APACHE 是版权和 Apache-2.0 授权通知，引用完整许可证，不能误认为完整 Apache-2.0 文本。原始通知随证据保留；实际许可选择、完整文本及适用范围仍须审核。
- quad-rand 0.2.3：精确上游 commit 的 9 个普通文件与原始 crate 的对应文件匹配，只有 Cargo.toml 第 6 行 MIT 声明；未找到独立许可证/版权通知或其他内联候选文本。声明不等同完整通知。保持 no_notice_candidates，须取得与该版本匹配的权利人授权/通知材料，或者独立审查替代依赖。此结论不等同认定该 crate 无许可证。

原始 dasp 通知及其准确来源见 [归档说明](third-party/dasp_sample/0.11.0/PROVENANCE.md)。实际 M5-2C 审计见 [验收记录](acceptance/macroquad/2026-12-13-m52c.md)。

## 发行阻塞

证据集合包含项目精确源码及 54 个当前 Linux 目标解析的原始第三方源码归档。解析集包括构建/测试依赖；尚未审查完整对应源码义务、系统库、工具链、素材与许可证选择，不是已经批准的完整对应源码发行包。已找到的许可证候选仍 review=pending。禁止将开发包、证据文件或通过的 CI 当作授权发行。

macOS/Windows 原生开发包的实现可以继续，但每个平台必须独立收集该目标解析的依赖与资产材料。公开发行仍受 RELEASE.md 所有门禁约束。本阶段不创建 Tag、签名或 Release。

常规 CI 只增加 10 项纯 Python/本地 Git 测试，无外网获取、额外 Job、矩阵或归档上传。
