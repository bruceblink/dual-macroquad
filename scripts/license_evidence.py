#!/usr/bin/env python3
"""Collect exact native-source and upstream notice evidence. Not a release approval."""
import argparse
import io
import json
import re
import shutil
import subprocess
import tarfile
import tempfile
from pathlib import Path

import audit_native as audit
import package_native as native

# Exact locked crate identities, not an inferred license selection. A dependency
# update must be separately reviewed before adding another mapping.
TARGETS = {
    "dasp_sample-0.11.0": {
        "repository": "https://github.com/RustAudio/dasp",
        "commit": "97c3bb9b2363c0b46ac1633858bf1054fd02a980",
        "tree": "7f2882422d2682b4a01883c6ea8009e876316a7d",
        "crate_sha256": "0c87e182de0887fd5361989c677c4e8f5000cd9491d6d563161a8f3a5519fc7f",
        "subdir": "dasp_sample",
    },
    "quad-rand-0.2.3": {
        "repository": "https://github.com/not-fl3/quad-rand",
        "commit": "e110e57ea050a48c6a04d821fa3963c3b6d0f9d0",
        "tree": "a9d6d073960e45a88a2843e8168c558a74f845cf",
        "crate_sha256": "5a651516ddc9168ebd67b24afd085a718be02f8858fe406591b013d101ce2f40",
        "subdir": "",
    },
}
INLINE = re.compile(r"copyright|license|licence|permission is hereby|all rights reserved|redistribution", re.I)
GENERATED = {".cargo_vcs_info.json", "Cargo.toml", ".cargo-ok"}


def record(path, root):
    return {"path": path.relative_to(root).as_posix(),
            "sha256": native.digest(path.read_bytes()), "bytes": path.stat().st_size}


def regular_files(raw, prefix=None):
    result = {}
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:*") as archive:
        for member in archive:
            parts = audit.safe_parts(member.name)
            if prefix is not None:
                if parts[0] != prefix:
                    raise ValueError("unexpected crate prefix")
                parts = parts[1:]
            if member.isdir():
                continue
            relative = "/".join(parts)
            if not member.isfile() or not relative or relative in result:
                raise ValueError(f"invalid or duplicate source member: {member.name}")
            if member.size > 128 * 1024 * 1024:
                raise ValueError(f"oversized source member: {member.name}")
            result[relative] = archive.extractfile(member).read()
    return result


def compare_sources(crate, upstream, target):
    """Compare original crate bytes against the exact upstream package subtree.

    Cargo rewrites Cargo.toml and creates VCS metadata. Compare Cargo.toml.orig
    to the upstream original manifest. A crate Cargo.lock absent upstream is
    separately recorded, not used as this workspace's lockfile.
    """
    vcs = json.loads(crate[".cargo_vcs_info.json"])
    if vcs["git"]["sha1"] != target["commit"] or vcs.get("git", {}).get("dirty", False):
        raise ValueError("crate VCS identity mismatch or dirty archive")
    if "path_in_vcs" in vcs and vcs["path_in_vcs"] != target["subdir"]:
        raise ValueError("crate upstream path mismatch")
    if "Cargo.toml.orig" not in crate:
        raise ValueError("original Cargo manifest absent")
    prefix = target["subdir"] + "/" if target["subdir"] else ""
    matched, generated = [], []
    for relative, data in sorted(crate.items()):
        if relative in GENERATED:
            generated.append(relative)
            continue
        original = "Cargo.toml" if relative == "Cargo.toml.orig" else relative
        key = prefix + original
        if relative == "Cargo.lock" and key not in upstream:
            generated.append(relative)
            continue
        if upstream.get(key) != data:
            raise ValueError(f"crate/upstream source mismatch: {relative}")
        matched.append(relative)
    if "Cargo.toml.orig" not in matched or not any(p.startswith("src/") for p in matched):
        raise ValueError("no matching original package source")
    return matched, generated


def upstream_evidence(package, crate_bytes, target, repository, output):
    name = f"{package['name']}-{package['version']}"
    expected = target["crate_sha256"]
    if package["crate"]["sha256"] != expected or native.digest(crate_bytes) != expected:
        raise ValueError(f"review target lock identity changed: {name}")
    revision = target["commit"]
    tree = native.run(["git", "rev-parse", revision + "^{tree}"], repository).strip()
    if tree != target["tree"]:
        raise ValueError(f"upstream tree identity mismatch: {name}")
    # Git archive includes the commit ID. Reconstruct the full tree, then
    # compare actual packaged source bytes rather than trusting a repo URL.
    raw = native.run(["git", "archive", "--format=tar", revision], repository, binary=True)
    archived_revision = subprocess.check_output(["git", "get-tar-commit-id"], input=raw).decode().strip()
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
        actual_tree = native.source_tree(archive)
    if archived_revision != revision or actual_tree != tree:
        raise ValueError(f"upstream archive identity mismatch: {name}")
    crate = regular_files(crate_bytes, name)
    upstream = regular_files(raw)
    matched, generated = compare_sources(crate, upstream, target)

    folder = output / "upstream" / name
    folder.mkdir(parents=True)
    archive_path = folder / "source.tar.gz"
    native.write_gzip(archive_path, raw)
    notice_records, inline_matches = [], []
    for relative, data in sorted(upstream.items()):
        if audit.NOTICE.match(relative.rsplit("/", 1)[-1]):
            path = folder / "notices" / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
            notice_records.append({**record(path, output), "upstream_path": relative,
                                   "git_blob": native.git_object(b"blob", data).hex()})
        # For the small missing-notice crate, record potential inline signals
        # with locations only. A heuristic scan cannot prove absence of rights.
        if name == "quad-rand-0.2.3" and b"\0" not in data:
            lines = [i for i, line in enumerate(data.decode("utf-8", errors="replace").splitlines(), 1)
                     if INLINE.search(line)]
            if lines:
                inline_matches.append({"upstream_path": relative, "lines": lines})
    return {"package": name, "repository": target["repository"], "commit": revision,
            "tree": tree, "crate_sha256": expected, "subdir": target["subdir"],
            "upstream_archive": record(archive_path, output),
            "matched_original_files": matched, "cargo_generated_files": generated,
            "upstream_file_count": len(upstream), "notices": notice_records,
            "inline_candidate_locations": inline_matches,
            "notice_material_status": "upstream_candidates_recovered" if notice_records else "no_notice_candidates",
            "review": "pending"}


def file_manifest(root):
    result = []
    for path in sorted(root.rglob("*")):
        if path.is_symlink() or not (path.is_file() or path.is_dir()):
            raise ValueError(f"unexpected evidence file type: {path}")
        if path.is_file() and path.relative_to(root).as_posix() != "EVIDENCE.json":
            result.append(record(path, root))
    return result


def collect(bundle, upstream_dir, output, revision, ceiling):
    bundle, upstream_dir = Path(bundle).resolve(), Path(upstream_dir).resolve()
    output = Path(output).absolute()
    if output.exists() or output.is_symlink():
        raise ValueError("output already exists")
    info = native.verify(bundle)
    if info["revision"] != revision:
        raise ValueError("bundle revision mismatch")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".dual-license-", dir=output.parent) as tmp:
        evidence = Path(tmp) / "evidence"
        # Freshly rebuild the audit from the exact source bundle and original
        # locked registry archives, rather than trusting a previous report.
        report = audit.audit(bundle, evidence, revision, ceiling)
        sources = evidence / "project"
        sources.mkdir()
        source = bundle / info["source_archive"]["name"]
        shutil.copyfile(source, sources / source.name)
        if native.digest((sources / source.name).read_bytes()) != info["source_archive"]["sha256"]:
            raise ValueError("project source copy mismatch")
        supplements, unresolved = [], []
        for package in report["registry_packages"]:
            name = f"{package['name']}-{package['version']}"
            if not package["findings"]:
                continue
            remaining = list(package["findings"])
            if name in TARGETS and "no_notice_candidates" in remaining:
                supplement = upstream_evidence(package, (evidence / package["crate"]["path"]).read_bytes(),
                                               TARGETS[name], upstream_dir / name, evidence)
                supplements.append(supplement)
                if supplement["notices"]:
                    # The material gap is supplemented; legal coverage remains pending.
                    remaining.remove("no_notice_candidates")
            if remaining:
                unresolved.append({"package": name, "findings": remaining})
        manifest = {
            "schema": 1, "revision": revision, "tree": info["tree"],
            "binary_archive_sha256": report["binary_archive_sha256"],
            "project_source_archive": record(sources / source.name, evidence),
            "cargo_lock_sha256": info["cargo_lock_sha256"], "target": native.TARGET,
            "glibc_ceiling": ceiling, "abi_pass": report["abi_pass"],
            "registry_count": len(report["registry_packages"]),
            "registry_notice_count": sum(len(p["notices"]) for p in report["registry_packages"]),
            "supplements": supplements, "unresolved_notice_findings": unresolved,
            "license_review": "pending", "corresponding_source_review": "pending",
            "system_library_and_asset_review": "pending", "publication_authorized": False,
            "files": file_manifest(evidence),
        }
        (evidence / "EVIDENCE.json").write_bytes(native.json_bytes(manifest))
        verify(evidence, revision, report["binary_archive_sha256"])
        if output.exists() or output.is_symlink():
            raise ValueError("output appeared during collection")
        evidence.rename(output)
    return manifest


def verify(directory, revision, binary_sha256):
    """Recheck a trusted evidence set against independently supplied identity."""
    directory = Path(directory)
    data = json.loads((directory / "EVIDENCE.json").read_text(encoding="utf-8"))
    if (data["schema"] != 1 or not re.fullmatch(native.SHA, revision)
            or not native.HEX.fullmatch(binary_sha256)
            or data["revision"] != revision or data["binary_archive_sha256"] != binary_sha256
            or data["publication_authorized"] is not False
            or any(data[k] != "pending" for k in
                   ("license_review", "corresponding_source_review", "system_library_and_asset_review"))):
        raise ValueError("evidence identity or review status mismatch")
    if data["files"] != file_manifest(directory):
        raise ValueError("evidence file set or checksum mismatch")
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    make = sub.add_parser("collect")
    make.add_argument("bundle", type=Path)
    make.add_argument("--upstream-dir", type=Path, required=True)
    make.add_argument("--expected-revision", required=True)
    make.add_argument("--max-glibc", default="2.35")
    make.add_argument("--out", type=Path, required=True)
    check = sub.add_parser("verify")
    check.add_argument("directory", type=Path)
    check.add_argument("--expected-revision", required=True)
    check.add_argument("--binary-sha256", required=True)
    args = parser.parse_args()
    try:
        if args.command == "collect":
            result = collect(args.bundle, args.upstream_dir, args.out,
                             args.expected_revision, args.max_glibc)
        else:
            result = verify(args.directory, args.expected_revision, args.binary_sha256)
    except (ValueError, OSError, KeyError, TypeError, tarfile.TarError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Source evidence rejected: {error}\n")
    print(f"Registry source archives: {result['registry_count']}")
    print(f"Unresolved notice findings: {len(result['unresolved_notice_findings'])}")
    print("License, corresponding-source and system/asset review pending; publication NOT authorized.")
    if args.command == "collect" and (not result["abi_pass"] or result["unresolved_notice_findings"]):
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
