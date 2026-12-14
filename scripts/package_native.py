#!/usr/bin/env python3
"""Build/verify a Linux x86_64 development bundle, never a Release authorization."""
import argparse
import gzip
import hashlib
import io
import json
import platform
import re
import struct
import subprocess
import tarfile
import tempfile
from pathlib import Path

from check_release import VERSION_PATTERN as VERSION, validate
import tomllib

ROOT = Path(__file__).resolve().parent.parent
TARGET = "x86_64-unknown-linux-gnu"
BINARIES = ("bin/dual-client", "bin/dual-relay")
PAYLOAD = (*BINARIES, "LICENSE", "RUN.md", "DEPENDENCIES.json")
SHA = r"[0-9a-f]{40}"
NAME = re.compile(rf"dual-dev-v({VERSION})-([0-9a-f]{{12}})-linux-x86_64-gnu")
HEX = re.compile(r"[0-9a-f]{64}")


def run(args, cwd=ROOT, binary=False):
    return subprocess.check_output(args, cwd=cwd, text=not binary)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def json_bytes(value):
    return (json.dumps(value, sort_keys=True, indent=2) + "\n").encode()


def write_gzip(path, data):
    with path.open("wb") as stream:
        with gzip.GzipFile(filename="", fileobj=stream, mode="wb", mtime=0) as compressed:
            compressed.write(data)


def elf_check(data):
    if len(data) < 64 or data[:7] != b"\x7fELF\x02\x01\x01":
        raise ValueError("not a little-endian ELF64 binary")
    kind, machine = struct.unpack_from("<HH", data, 16)
    if kind not in (2, 3) or machine != 62:
        raise ValueError("not an x86_64 executable")


def archive_payload(path, name, files):
    """Fixed order/modes/timestamps; this normalizes the archive, not the build."""
    with path.open("wb") as stream:
        with gzip.GzipFile(filename="", fileobj=stream, mode="wb", mtime=0) as compressed:
            with tarfile.open(fileobj=compressed, mode="w") as archive:
                for relative, data in sorted(files.items()):
                    member = tarfile.TarInfo(f"{name}/{relative}")
                    member.size = len(data)
                    member.mode = 0o755 if relative in BINARIES else 0o644
                    archive.addfile(member, io.BytesIO(data))


def read_bundle(path, name):
    expected = {f"{name}/{relative}" for relative in (*PAYLOAD, "BUILD.json")}
    files = {}
    with tarfile.open(path, "r:gz") as archive:
        for member in archive:
            if member.name not in expected or member.name in files or not member.isfile():
                raise ValueError(f"unexpected, duplicate or nonregular member: {member.name}")
            relative = member.name[len(name) + 1:]
            mode = 0o755 if relative in BINARIES else 0o644
            if member.mode != mode or member.size > 128 * 1024 * 1024:
                raise ValueError(f"invalid mode or size: {member.name}")
            files[member.name] = archive.extractfile(member).read()
    if set(files) != expected:
        raise ValueError("bundle member set mismatch")
    return {path[len(name) + 1:]: data for path, data in files.items()}


def git_object(kind, data):
    # Git SHA-1 object identity (not a cryptographic release signature).
    return hashlib.sha1(kind + b" " + str(len(data)).encode() + b"\0" + data,
                        usedforsecurity=False).digest()


def source_tree(archive):
    """Reconstruct the Git tree from archive bytes and executable bits.

    Only ordinary files/directories are supported in this package contract.
    Reject ambiguous names, paths escaping the archive, links and collisions.
    """
    root = {}
    seen = set()
    for member in archive:
        parts = member.name.split("/")
        if (not parts or any(part in ("", ".", "..") for part in parts)
                or member.name in seen or not (member.isfile() or member.isdir())):
            raise ValueError(f"invalid source member: {member.name}")
        seen.add(member.name)
        folder = root
        for part in parts[:-1]:
            folder = folder.setdefault(part, {})
            if not isinstance(folder, dict):
                raise ValueError("source path collision")
        leaf = parts[-1]
        if member.isdir():
            if not isinstance(folder.setdefault(leaf, {}), dict):
                raise ValueError("source path collision")
        else:
            if leaf in folder:
                raise ValueError("source path collision")
            data = archive.extractfile(member).read()
            mode = b"100755" if member.mode & 0o111 else b"100644"
            folder[leaf] = (mode, git_object(b"blob", data))

    def tree(folder):
        entries = []
        for name, value in folder.items():
            key = name.encode("utf-8", "surrogateescape")
            if isinstance(value, dict):
                # Git does not track empty directories.
                if not value:
                    raise ValueError("empty source directory")
                mode, oid = b"40000", tree(value)
                sort_key = key + b"/"
            else:
                mode, oid = value
                sort_key = key
            entries.append((sort_key, mode + b" " + key + b"\0" + oid))
        return git_object(b"tree", b"".join(entry for _, entry in sorted(entries)))

    return tree(root).hex()


def verify_source_version(archive, expected):
    """Bind the package's version to its archived workspace and lockfile.

    This repository uses an explicit Cargo workspace member list. Fail closed
    on unsupported glob/path forms instead of treating a partial set as all
    workspace crates.
    """
    def read(relative):
        member = archive.getmember(relative)
        if not member.isfile():
            raise ValueError(f"source metadata is not a regular file: {relative}")
        return archive.extractfile(member).read().decode("utf-8")

    workspace = tomllib.loads(read("Cargo.toml"))["workspace"]
    members = workspace["members"]
    if not isinstance(members, list) or not members:
        raise ValueError("source requires explicit workspace members")
    packages = {}
    for member in members:
        if (not isinstance(member, str)
                or not re.fullmatch(r"[A-Za-z0-9_.-]+(?:/[A-Za-z0-9_.-]+)*", member)
                or any(part in (".", "..") for part in member.split("/"))):
            raise ValueError(f"unsupported source workspace member: {member}")
        package = tomllib.loads(read(f"{member}/Cargo.toml"))["package"]
        name, version = package["name"], package["version"]
        if version == {"workspace": True}:
            version = workspace["package"]["version"]
        if name in packages or not isinstance(version, str):
            raise ValueError("duplicate workspace crate or invalid source version")
        packages[name] = version
    version = validate(packages, tomllib.loads(read("Cargo.lock"))["package"], read("CHANGELOG.md"))
    if version != expected:
        raise ValueError(f"source workspace version mismatch: {version} != {expected}")


def verify(directory):
    """Verify exact external hashes, member allowlist and internal file hashes."""
    directory = Path(directory)
    lines = (directory / "SHA256SUMS").read_text(encoding="ascii").splitlines()
    checksums = {}
    for line in lines:
        match = re.fullmatch(r"([0-9a-f]{64})  ([A-Za-z0-9._-]+)", line)
        if not match or match[2] in checksums:
            raise ValueError("malformed or duplicate checksum record")
        checksums[match[2]] = match[1]
    bundles = [n for n in checksums if n.endswith(".tar.gz") and not n.endswith("-source.tar.gz")]
    if len(bundles) != 1 or len(checksums) != 2:
        raise ValueError("expected one binary bundle and one source archive")
    bundle = bundles[0]
    name = bundle.removesuffix(".tar.gz")
    match = NAME.fullmatch(name)
    if not match:
        raise ValueError("invalid development bundle name")
    source = f"{name}-source.tar.gz"
    if set(checksums) != {bundle, source}:
        raise ValueError("source archive name mismatch")
    for filename, expected in checksums.items():
        if digest((directory / filename).read_bytes()) != expected:
            raise ValueError(f"archive checksum mismatch: {filename}")
    files = read_bundle(directory / bundle, name)
    info = json.loads(files.pop("BUILD.json"))
    if (info["schema"] != 1 or info["kind"] != "development"
            or info["publication_authorized"] is not False
            or info["license_audit"] != "pending"
            or set(info["abi"]) != set(BINARIES)
            or info["target"] != TARGET or info["version"] != match[1]
            or not re.fullmatch(SHA, info["revision"])
            or info["revision"][:12] != match[2]
            or not re.fullmatch(SHA, info["tree"])
            or not HEX.fullmatch(info["cargo_lock_sha256"])
            or info["source_archive"] != {"name": source, "sha256": checksums[source]}
            or set(info["files"]) != set(PAYLOAD)):
        raise ValueError("build metadata mismatch")
    for relative in PAYLOAD:
        data = files[relative]
        if info["files"][relative] != {"sha256": digest(data), "bytes": len(data)}:
            raise ValueError(f"payload checksum mismatch: {relative}")
    for relative in BINARIES:
        elf_check(files[relative])
    # git archive embeds the full commit id in a global pax header.
    with gzip.open(directory / source, "rb") as stream:
        revision = subprocess.check_output(["git", "get-tar-commit-id"], input=stream.read()).decode().strip()
    if revision != info["revision"]:
        raise ValueError("source archive commit mismatch")
    with tarfile.open(directory / source, "r:gz") as archive:
        for relative, expected in (
            ("Cargo.lock", info["cargo_lock_sha256"]),
            ("LICENSE", digest(files["LICENSE"])),
            ("docs/NATIVE_RUN.md", digest(files["RUN.md"])),
        ):
            member = archive.getmember(relative)
            if not member.isfile() or digest(archive.extractfile(member).read()) != expected:
                raise ValueError(f"source content mismatch: {relative}")
    with tarfile.open(directory / source, "r:gz") as archive:
        if source_tree(archive) != info["tree"]:
            raise ValueError("source archive tree mismatch")
    with tarfile.open(directory / source, "r:gz") as archive:
        verify_source_version(archive, info["version"])
    return info


def binary_abi(path):
    elf_check(path.read_bytes())
    dynamic = run(["readelf", "-d", str(path)])
    versions = run(["readelf", "--version-info", str(path)])
    # GLIBC_PRIVATE or newer/non-numeric requirements must be reported as-is.
    glibc = sorted(set(re.findall(r"\bGLIBC_[A-Za-z0-9_.]+", versions)))
    needed = sorted(set(re.findall(r"Shared library: \[([^\]]+)\]", dynamic)))
    return {"needed": needed, "glibc_symbols": glibc}


def build(revision, out, offline=False, baseline=None):
    out = Path(out).absolute()
    if out.exists() or out.is_symlink():
        raise ValueError("output directory must not already exist")
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        raise ValueError("only native Linux x86_64 packaging is implemented")
    commit = run(["git", "rev-parse", "--verify", "--end-of-options", revision + "^{commit}"]).strip()
    tree = run(["git", "rev-parse", commit + "^{tree}"]).strip()
    source_tar = run(["git", "archive", "--format=tar", commit], binary=True)
    with tarfile.open(fileobj=io.BytesIO(source_tar), mode="r:") as archive:
        if source_tree(archive) != tree:
            raise ValueError("selected source archive does not match the Git tree")
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".dual-package-", dir=out.parent) as temporary:
        temp = Path(temporary)
        source = temp / "source"
        source.mkdir()
        # Build only the selected committed bytes, never the dirty worktree.
        with tarfile.open(fileobj=io.BytesIO(source_tar), mode="r:") as archive:
            archive.extractall(source, filter="data")
        builder_facts = None
        if baseline is not None:
            from linux_baseline import JammyBuilder
            if not offline:
                raise ValueError("isolated baseline build requires --offline")
            builder = JammyBuilder(*baseline, temp)
            builder_facts = builder.facts()
            capture = builder.capture
            execute = builder.execute
        else:
            def capture(args):
                return run(args, source)

            def execute(args):
                subprocess.run(args, cwd=source, check=True)

        rustc = capture(["rustc", "-vV"])
        if f"host: {TARGET}" not in rustc.splitlines():
            raise ValueError(f"unexpected native Rust host: {rustc}")
        cargo = capture(["cargo", "--version"]).strip()
        flags = ["--locked"] + (["--offline"] if offline else [])
        metadata = json.loads(capture([
            "cargo", "metadata", *flags, "--format-version", "1", "--filter-platform", TARGET
        ]))
        members = set(metadata["workspace_members"])
        packages = {p["name"]: p["version"] for p in metadata["packages"] if p["id"] in members}
        lock = (source / "Cargo.lock").read_bytes()
        version = validate(packages, tomllib.loads(lock.decode())["package"],
                           (source / "CHANGELOG.md").read_text(encoding="utf-8"))
        name = f"dual-dev-v{version}-{commit[:12]}-linux-x86_64-gnu"
        if not NAME.fullmatch(name):
            raise ValueError("development version unsupported")
        target_dir = temp / "target"
        command = ["cargo", "build", *flags, "--release", "--target", TARGET,
                   "--target-dir", str(target_dir), "-p", "dual-client", "-p", "dual-relay"]
        execute(command)
        if (source / "Cargo.lock").read_bytes() != lock:
            raise ValueError("lockfile changed during build")
        delivery = temp / "delivery"
        delivery.mkdir()
        source_name = f"{name}-source.tar.gz"
        write_gzip(delivery / source_name, source_tar)
        source_record = {"name": source_name, "sha256": digest((delivery / source_name).read_bytes())}
        files = {"LICENSE": (source / "LICENSE").read_bytes(),
                 "RUN.md": (source / "docs" / "NATIVE_RUN.md").read_bytes()}
        abi = {}
        for relative in BINARIES:
            path = target_dir / TARGET / "release" / Path(relative).name
            files[relative] = path.read_bytes()
            abi[relative] = binary_abi(path)
        if builder_facts is not None:
            from audit_native import abi_findings
            from linux_baseline import GLIBC
            if abi_findings(abi, GLIBC):
                raise ValueError("isolated build exceeds GLIBC 2.35 ceiling")
        # This is a dependency inventory, not a completed legal/license review.
        inventory = sorted(
            ({"name": p["name"], "version": p["version"], "source": p["source"],
              "license": p["license"], "license_file": p["license_file"]}
             for p in metadata["packages"] if p["id"] not in members),
            key=lambda p: (p["name"], p["version"], p["source"] or ""),
        )
        files["DEPENDENCIES.json"] = json_bytes(inventory)
        info = {
            "schema": 1, "kind": "development", "publication_authorized": False,
            "version": version, "revision": commit, "tree": tree, "target": TARGET,
            "cargo_lock_sha256": digest(lock), "source_archive": source_record,
            "rustc": rustc.strip(), "cargo": cargo,
            "builder_glibc": capture(["getconf", "GNU_LIBC_VERSION"]).strip(),
            "build_command": ["cargo", "build", *flags, "--release", "--target", TARGET,
                              "-p", "dual-client", "-p", "dual-relay"],
            "abi": abi, "license_audit": "pending",
            "files": {p: {"sha256": digest(data), "bytes": len(data)} for p, data in files.items()},
        }
        if builder_facts is not None:
            info["builder_baseline"] = builder_facts
        files["BUILD.json"] = json_bytes(info)
        bundle_name = f"{name}.tar.gz"
        archive_payload(delivery / bundle_name, name, files)
        (delivery / "SHA256SUMS").write_text(
            "".join(f"{digest((delivery / n).read_bytes())}  {n}\n"
                    for n in sorted((bundle_name, source_name))), encoding="ascii")
        verify(delivery)
        if out.exists() or out.is_symlink():
            raise ValueError("output directory appeared during build")
        delivery.rename(out)
    return info


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    subs = parser.add_subparsers(dest="command", required=True)
    make = subs.add_parser("build", help="build a development bundle from committed source")
    make.add_argument("--revision", default="HEAD")
    make.add_argument("--out", type=Path, required=True)
    make.add_argument("--offline", action="store_true")
    make.add_argument("--linux-rootfs", type=Path)
    make.add_argument("--rust-toolchain-dir", type=Path)
    make.add_argument("--cargo-registry-dir", type=Path)
    check = subs.add_parser("verify", help="verify an already produced bundle")
    check.add_argument("directory", type=Path)
    args = parser.parse_args()
    try:
        if args.command == "build":
            baseline = (args.linux_rootfs, args.rust_toolchain_dir, args.cargo_registry_dir)
            if any(baseline) and not all(baseline):
                raise ValueError("provide all three baseline directory arguments")
            info = build(args.revision, args.out, args.offline, baseline if all(baseline) else None)
        else:
            info = verify(args.directory)
    except (ValueError, OSError, KeyError, TypeError, tarfile.TarError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Native package rejected: {error}\n")
    print(f"Development bundle verified: {info['version']} {info['revision']} {info['target']}")
    print("Not a signed or authorized Release.")


if __name__ == "__main__":
    main()
