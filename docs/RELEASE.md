# Dual Release 规范

## 1. 适用范围和状态

本规范适用于 bruceblink/dual-macroquad。独立项目使用 SemVer（MAJOR.MINOR.PATCH），Tag 格式为 `vMAJOR.MINOR.PATCH`，开发预览可以包含 SemVer 预发行后缀，例如 `v0.1.0-preview.1`。全部 workspace crate 统一版本；Cargo.lock 必须同步。不改历史 Java 项目，不重用其 Tag。

当前 `0.1.0-preview.1` 是开发预览版本。稳定发行对应 ROADMAP 的 M6；M6 之前可以发行明确标注为 prerelease 的开发预览，但必须明确目标平台、功能范围、剩余限制和实际验收证据。版本号本身不代表支持平台或稳定性。

发布状态：Unreleased → 版本准备 PR → PR CI 通过 → 合并 main → **同一 main 提交的 push CI 通过** → 签名 Tag → 产物/签名验收 → GitHub Release 草稿 → 正式发布及复核。失败即停止，不跳过门禁。

## 2. 版本准备 PR

独立分支提交 `release: prepare vX.Y.Z[-PRERELEASE]`。确定版本、发行类型、支持平台和功能范围；更新全部 crate 的 Cargo.toml 和 Cargo.lock，将 Unreleased 中本次内容移动到 `## [X.Y.Z[-PRERELEASE]] - YYYY-MM-DD`，保留空的 Unreleased 顶层。同步 README、ROADMAP、DEPLOYMENT 及用户可见限制，记录验收证据。禁止在此阶段创建正式 Tag。

三平台开发包使用与版本检查器相同的 SemVer 核心及可选 prerelease 语法（不含 build metadata），校验归档中的实际 workspace 版本与文件名/元数据一致。macOS 的数字 CFBundleShortVersionString 与完整预发行标识分别记录。此修复不改变任何 Tag、签名及公开发行门禁。

本地验证：

```bash
python3 scripts/check_release.py --version X.Y.Z
cargo +stable fmt --all -- --check
cargo +stable clippy --locked --workspace --all-targets -- -D warnings
cargo +stable test --locked --workspace
cargo +stable build --locked --workspace --release
```

PR 必须通过 CI 并审查变更后 Rebase 合并。版本检查验证 crate 与锁文件一致，且指定发行版本有唯一有效日期的 Changelog 条目。它不代替功能验收。

## 3. 正式 Tag 前硬门禁

在干净工作区获取远端 main 与 Tag。使用 GitHub CLI（已授权本仓库）、jq 和 Git。下面的命令仅在真正准备发行时运行。设置 VERSION 为已准备的真实版本，不使用示例占位符直接发布。

```bash
set -euo pipefail
REPO=bruceblink/dual-macroquad
: "${VERSION:?Set the approved release version}"
TAG="v$VERSION"
git fetch origin main --tags
test -z "$(git status --porcelain)"
SHA="$(git rev-parse HEAD)"
test "$SHA" = "$(git rev-parse origin/main)"
python3 scripts/check_release.py --version "$VERSION"
test -z "$(git tag -l "$TAG")"
REMOTE_TAG="$(git ls-remote --tags origin "refs/tags/$TAG")"
test -z "$REMOTE_TAG"
RUN="$(gh api --method GET "repos/$REPO/actions/workflows/ci.yml/runs" \
  -f head_sha="$SHA" -f branch=main -f event=push -F per_page=100 | \
  jq -er --arg sha "$SHA" '.workflow_runs | sort_by(.run_number) | last |
    select(.head_sha == $sha and .head_branch == "main" and
    .event == "push" and .status == "completed" and
    .conclusion == "success") | .id')"
gh api "repos/$REPO/actions/runs/$RUN/jobs?per_page=100" | jq -e '
  .jobs | any(.name == "Rust format, lint, test and release build" and
    .status == "completed" and .conclusion == "success" and
    ([.steps[] | select(.conclusion == "success") | .name] as $ok |
      ["Check release metadata and regression tests", "Check formatting",
       "Strict Clippy", "Test workspace and frozen replay fixtures",
       "Check smoke script syntax", "Build native release"] |
      all(. as $step | $ok | index($step) != null)))'
```

检查所选 run 的每个必需步骤真实执行且成功，不接受 skipped、cancelled、neutral 或仅 PR CI。记录 run ID、job ID、提交 SHA、测试结果和平台验收记录。重新查询 main 的远端 SHA；若主线移动，重新选择和验证候选提交。确保没有并行发布者、同名 Tag 或 Release。

稳定版本正式 Tag 必须由授权维护者的已登记签名密钥签发。开发预览仍须保持 Tag 与 CI 提交一致；本项目当前预览不执行可信签名步骤，也不得把未签名预览描述为稳定发行。验证签名及可信指纹（不是仅有签名即可信），随后推送：

```bash
test "$(git ls-remote origin refs/heads/main | cut -f1)" = "$SHA"
git tag -s "$TAG" "$SHA" -m "Dual $TAG"
git verify-tag "$TAG"
test "$(git rev-list -n 1 "$TAG")" = "$SHA"
git push origin "refs/tags/$TAG"
git ls-remote origin "refs/tags/$TAG" "refs/tags/$TAG^{}"
```

核对远端 annotated Tag 的 peeled SHA 等于候选 SHA。不得使用轻量 Tag、未验证签名、移动或覆盖已发布 Tag。无授权签名身份或 CI 证据时停止；不能代替签名者生成或冒用密钥。本规范目前由维护者执行，仓库尚未配置强制 Tag ruleset 或自动发布工作流。

## 4. 发行产物、签名与镜像

从已签名 Tag 指向的干净提交构建。仅发布实际验收的 OS/架构，记录工具链、构建命令、Cargo.lock、CI 链接及 smoke 结果。每个包提供二进制、LICENSE、必要的运行说明、源码获取方式（对应签名 Tag）和 SHA-256 清单；遵循 AGPL-3.0-only 与第三方许可证义务。不要把 Linux CI 构建当作 macOS/Windows 安装验收。

产物命名建议为 `dual-vX.Y.Z-<os>-<arch>.<extension>`。对所有发布包计算 SHA256SUMS，并使用授权发布密钥签署该清单（例如 GPG detached signature）。下载者验证可信指纹、清单签名及每个文件散列。需要平台签名的安装包必须另外验证平台签名及公证状态。

M5-1 的 [原生开发包契约](PACKAGING.md) 只验证本地开发包：文件名含 dev，publication_authorized=false，license_audit=pending。即使校验和解包 smoke 通过，也不授权将其作为 GitHub Release 资产发布。正式发行须选择实际验收的 ABI/平台基线，补齐完整对应源码及第三方许可证/通知，采用正式版本名并完成本规范签名门禁。[M5-2A 审计](NATIVE_AUDIT.md) 输出的 ABI 符号通过和 registry 归档证据不替代目标系统运行、完整许可证审核或发行授权。

M5-2C [许可证与对应源码证据](LICENSE_EVIDENCE.md) 关联精确开发包、原始 registry 归档及上游提交。当前 quad-rand 0.2.3 的通知材料缺项仍未解除；已找回的 dasp_sample 通知仍待法律与对应源码审核。证据完整性校验不能授权发行，未完成的审核不得标记 N/A。

M5-3A [macOS App Bundle 契约](MACOS_PACKAGING.md) 只允许本地开发 ad-hoc 签名，不是 Developer ID、平台公证或可信发行签名；原生专项验收未完成。即使结构或 ad-hoc 校验成功，也不得绕过正式发行门禁。

M5-4A [Windows x64 便携开发包契约](WINDOWS_PACKAGING.md) 只定义未签名开发 ZIP，不是 Authenticode、安装器或已验收 Windows 发行。PE 结构与跨目标类型检查不能替代原生链接、运行、签名及独立发行验收。

当前无 OCI 镜像，本项标记 N/A。未来存在镜像时，使用不可变 digest 拉取候选镜像并运行 smoke；核验镜像的版本、revision、平台、SBOM、provenance 及 Cosign 签名（可信公钥或受约束的 OIDC issuer/identity）。只在通过验证后分发正式镜像引用；核对正式版本引用指向同一 digest。不接受仅检查可变 tag 或仅存在签名文件。

## 5. GitHub Release 与最终复核

以已经存在且验证过的 Tag 创建 Release 草稿，使用该版本 Changelog 作为说明，补充安装方法、真实支持平台、已知限制、CI 和产物校验方式。

```bash
gh release create "$TAG" --repo "$REPO" --verify-tag --draft \
  --title "Dual $TAG" --notes-file release-notes.md
# 开发预览须在创建时追加 --prerelease
```

显式上传已经验收的包、SHA256SUMS 和签名（不要使用 --clobber 覆盖既有资产）。使用 GitHub Release API/CLI 检查 Tag、草稿/预发行状态和资产名称；下载草稿资产到独立目录，再验证签名和 SHA-256。完成对应平台 smoke 后才执行：

```bash
gh release edit "$TAG" --repo "$REPO" --draft=false
gh release view "$TAG" --repo "$REPO" --json tagName,isDraft,isPrerelease,url,assets
```

正式发行后再次独立下载并核验产物与签名，核对 Tag 的 peeled SHA、CI、Release URL、资产哈希及镜像 digest（若适用）。将最终证据写入 Release notes 或独立审计记录。缺少必需证据时不得报告发布完成。

## 6. 异常与回滚

- CI 失败或缺失、版本冲突、签名失败、平台 smoke 失败：停止发布，修复后重新准备提交并通过 CI。
- Tag 已推送但发行失败：保留证据并阻止发布未验收的草稿；不得移动、覆盖或静默重用 Tag。由维护者确定新修复版本。
- 已发行产物发现缺陷：在 Release notes 标记影响范围，推荐前一已验收版本，使用新的补丁版本修复；若存在镜像则按已验收 digest 回滚。
- 镜像不存在时明确 N/A；签名、CI 或 GitHub Release 缺失不得用 N/A 掩盖。

发布记录至少包括：版本、发行类型、候选 SHA、PR、CI run/job、支持平台、smoke 证据、Tag 签名身份与验证、资产名/哈希/签名、镜像 digest/签名（或 N/A）、GitHub Release URL、最终结论和未覆盖项。
