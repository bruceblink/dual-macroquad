#!/usr/bin/env python3
"""Audit a trusted local development bundle against an explicit Linux ABI ceiling.

This is a developer evidence tool, not a license approval or release authorization.
"""
import argparse
import io
import json
import re
import subprocess
import tarfile
import tempfile
import tomllib
from pathlib import Path, PurePosixPath

import package_native as native

VERSION = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:\.(0|[1-9][0-9]*))?")
NAME = re.compile(r"[A-Za-z0-9_-]+")
NOTICE = re.compile(r"^(license|licence|copying|notice|copyright|unlicense|authors|third[-_]party|ofl)(?:$|[-_.0-9])", re.I)
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"


def version_tuple(value):
    match = VERSION.fullmatch(value)
    if not match:
        raise ValueError(f"invalid numeric GLIBC version: {value}")
    return tuple(int(part or 0) for part in match.groups())


def abi_findings(abi, ceiling):
    limit = version_tuple(ceiling)
    findings = []
    for name, record in sorted(abi.items()):
        for symbol in record["glibc_symbols"]:
            value = symbol.removeprefix("GLIBC_")
            if not symbol.startswith("GLIBC_") or not VERSION.fullmatch(value):
                findings.append({"binary": name, "symbol": symbol, "reason": "non_numeric_or_private"})
            elif version_tuple(value) > limit:
                findings.append({"binary": name, "symbol": symbol, "reason": "exceeds_ceiling"})
    return findings


def safe_parts(value):
    parts = value.split("/")
    if any(p in ("", ".", "..") or "\\" in p or "\0" in p for p in parts):
        raise ValueError(f"invalid registry archive path: {value}")
    return parts


def local_dependency_evidence(package, source, lock_checksum, output):
    """Accept only the explicitly reviewed path identity, not arbitrary local crates."""
    expected = source / "vendor/quad-rand/Cargo.toml"
    if (package["name"], package["version"], package["source"], package["license"]) != (
            "quad-rand", "0.2.3", None, "MIT") or Path(package["manifest_path"]).resolve() != expected.resolve():
        raise ValueError("unsupported local dependency identity")
    if lock_checksum is not None:
        raise ValueError("unexpected local dependency registry checksum")
    notice = expected.parent / "LICENSE"
    if not notice.is_file() or notice.is_symlink() or not notice.read_bytes().strip():
        raise ValueError("missing local dependency notice")
    data = notice.read_bytes()
    relative = "local/quad-rand-0.2.3/LICENSE"
    dest = output / relative
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_bytes(data)
    return {"name": "quad-rand", "version": "0.2.3", "source": "vendor/quad-rand",
            "notice": {"path": relative, "sha256": native.digest(data), "bytes": len(data)},
            "review": "pending"}


def registry_evidence(package, lock_checksum, crate_bytes, output):
    """Preserve the original lock-verified crate and candidate notices.

    Do not invent license texts or assume that a filename establishes legal coverage.
    """
    name, version = package["name"], package["version"]
    if not NAME.fullmatch(name) or not re.fullmatch(r"[A-Za-z0-9.+-]+", version):
        raise ValueError("invalid crate identity")
    if package["source"] != REGISTRY:
        raise ValueError(f"unsupported source: {package['source']}")
    if not native.HEX.fullmatch(lock_checksum) or native.digest(crate_bytes) != lock_checksum:
        raise ValueError(f"registry archive checksum mismatch: {name} {version}")
    prefix = f"{name}-{version}"
    source_rel = f"registry/{prefix}.crate"
    declared = package.get("license_file")
    declared_path = None
    if declared is not None:
        try:
            declared_path = "/".join(safe_parts(declared))
        except ValueError:
            pass
    notices = []
    seen = set()
    with tarfile.open(fileobj=io.BytesIO(crate_bytes), mode="r:gz") as archive:
        for member in archive:
            parts = safe_parts(member.name)
            if parts[0] != prefix or member.name in seen:
                raise ValueError(f"unexpected registry archive member: {member.name}")
            seen.add(member.name)
            if member.isdir():
                continue
            if len(parts) < 2 or not member.isfile():
                raise ValueError(f"nonregular registry archive member: {member.name}")
            relative = "/".join(parts[1:])
            if not NOTICE.match(parts[-1]) and relative != declared_path:
                continue
            if member.size > 16 * 1024 * 1024:
                raise ValueError(f"oversized notice: {member.name}")
            data = archive.extractfile(member).read()
            notice_rel = f"notices/{prefix}/{relative}"
            path = output / notice_rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
            notices.append({"archive_path": relative, "path": notice_rel,
                            "sha256": native.digest(data), "bytes": len(data)})
    source = output / source_rel
    source.parent.mkdir(parents=True, exist_ok=True)
    source.write_bytes(crate_bytes)
    notices.sort(key=lambda n: n["archive_path"])
    findings = []
    if not package.get("license") and declared is None:
        findings.append("missing_license_metadata")
    if not notices:
        findings.append("no_notice_candidates")
    if declared is not None and not any(n["archive_path"] == declared_path for n in notices):
        findings.append("declared_license_file_missing")
    return {"name": name, "version": version, "source": package["source"],
            "license": package.get("license"), "license_file": declared,
            "crate": {"path": source_rel, "sha256": lock_checksum, "bytes": len(crate_bytes)},
            "notices": notices, "findings": findings, "review": "pending"}


def cached_crate(package):
    # Cargo's registry src/<registry>/<name-version> and cache/<registry>
    # use the same registry directory. Only the crate archive is trusted after
    # checking the lockfile checksum, not the unpacked registry source.
    root = Path(package["manifest_path"]).parent
    if root.name != f"{package['name']}-{package['version']}" or root.parent.parent.name != "src":
        raise ValueError(f"unsupported registry layout: {package['name']}")
    path = root.parent.parent.parent / "cache" / root.parent.name / (root.name + ".crate")
    return path.read_bytes()


def audit(directory, output, expected_revision, ceiling):
    version_tuple(ceiling)
    if not re.fullmatch(native.SHA, expected_revision):
        raise ValueError("expected revision must be a full Git SHA")
    directory, output = Path(directory).absolute(), Path(output).absolute()
    if output.exists() or output.is_symlink():
        raise ValueError("audit output already exists")
    info = native.verify(directory)
    if info["revision"] != expected_revision:
        raise ValueError("bundle does not match expected revision")
    bundle_name = info["source_archive"]["name"].removesuffix("-source.tar.gz")
    files = native.read_bundle(directory / (bundle_name + ".tar.gz"), bundle_name)
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".dual-audit-", dir=output.parent) as tmp:
        temp = Path(tmp)
        evidence = temp / "evidence"
        evidence.mkdir()
        source = temp / "source"
        source.mkdir()
        with tarfile.open(directory / info["source_archive"]["name"], "r:gz") as archive:
            archive.extractall(source, filter="data")
        actual_abi = {}
        for relative in native.BINARIES:
            binary = temp / Path(relative).name
            binary.write_bytes(files[relative])
            actual_abi[relative] = native.binary_abi(binary)
        if actual_abi != info["abi"]:
            raise ValueError("ELF ABI metadata disagrees with actual binaries")
        findings = abi_findings(actual_abi, ceiling)
        # Inspect exactly the source and lock used by the bundle. No build,
        # dependency update or download occurs during this audit.
        metadata = json.loads(native.run([
            "cargo", "metadata", "--locked", "--offline", "--format-version", "1",
            "--filter-platform", native.TARGET,
        ], source))
        workspace = set(metadata["workspace_members"])
        packages = sorted((p for p in metadata["packages"] if p["id"] not in workspace),
                          key=lambda p: (p["name"], p["version"], p["source"] or ""))
        inventory = [{k: p[k] for k in ("name", "version", "source", "license", "license_file")}
                     for p in packages]
        if inventory != json.loads(files["DEPENDENCIES.json"]):
            raise ValueError("dependency inventory disagrees with locked source")
        lock = tomllib.loads((source / "Cargo.lock").read_text())["package"]
        checksums = {(p["name"], p["version"], p.get("source")): p.get("checksum") for p in lock}
        records, local_records = [], []
        for package in packages:
            identity = (package["name"], package["version"], package["source"])
            checksum = checksums.get(identity)
            if package["source"] is None:
                if identity not in checksums:
                    raise ValueError(f"missing locked local identity: {identity}")
                local_records.append(local_dependency_evidence(package, source, checksum, evidence))
                continue
            if not isinstance(checksum, str):
                raise ValueError(f"missing locked registry checksum: {identity}")
            records.append(registry_evidence(package, checksum, cached_crate(package), evidence))
        missing = [{"name": p["name"], "version": p["version"], "findings": p["findings"]}
                   for p in records if p["findings"]]
        report = {
            "schema": 1, "revision": info["revision"], "tree": info["tree"],
            "target": native.TARGET, "cargo_lock_sha256": info["cargo_lock_sha256"],
            "binary_archive_sha256": native.digest((directory / (bundle_name + ".tar.gz")).read_bytes()),
            "source_archive": info["source_archive"], "glibc_ceiling": ceiling,
            "abi": actual_abi, "abi_pass": not findings, "abi_findings": findings,
            "target_runtime_verified": False,
            "registry_packages": records, "local_packages": local_records, "notice_findings": missing,
            "license_audit": "pending", "publication_authorized": False,
        }
        (evidence / "AUDIT.json").write_bytes(native.json_bytes(report))
        if output.exists() or output.is_symlink():
            raise ValueError("audit output appeared during inspection")
        evidence.rename(output)
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--expected-revision", required=True)
    parser.add_argument("--max-glibc", required=True, help="explicit numeric ABI symbol ceiling")
    args = parser.parse_args()
    try:
        result = audit(args.directory, args.out, args.expected_revision, args.max_glibc)
    except (ValueError, OSError, KeyError, TypeError, tarfile.TarError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Native audit failed: {error}\n")
    print(f"ABI ceiling {result['glibc_ceiling']}: {'PASS' if result['abi_pass'] else 'FAIL'}")
    print(f"Registry archives verified: {len(result['registry_packages'])}")
    print(f"Packages with notice findings: {len(result['notice_findings'])}")
    print(f"Evidence: {args.out / 'AUDIT.json'}")
    print("Target runtime and license review pending; publication NOT authorized.")
    # Preserve evidence even when the compatibility gate fails.
    return 0 if result["abi_pass"] else 2


if __name__ == "__main__":
    raise SystemExit(main())
