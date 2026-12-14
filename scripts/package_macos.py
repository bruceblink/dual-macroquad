#!/usr/bin/env python3
"""Build and verify an unpublished Apple Silicon development App Bundle."""
import argparse
import io
import json
import os
import platform
import plistlib
import re
import shutil
import struct
import subprocess
import tarfile
import tempfile
import tomllib
from pathlib import Path

import package_native as native
from check_release import validate, version_core

TARGET = "aarch64-apple-darwin"
MINIMUM = "13.0"
BUNDLE_ID = "io.github.bruceblink.dual.dev"
NAME = re.compile(rf"dual-dev-v({native.VERSION})-([0-9a-f]{{12}})-macos-arm64")
APP = "Dual.app/Contents/"
BINARIES = (APP + "MacOS/dual-client", APP + "MacOS/dual-relay")
PLIST = APP + "Info.plist"
RESOURCES = (APP + "Resources/LICENSE", APP + "Resources/RUN.md")
SEAL = APP + "_CodeSignature/CodeResources"
PAYLOAD = (*BINARIES, PLIST, *RESOURCES, SEAL, "DEPENDENCIES.json")
DYLIB_COMMANDS = {0xc, 0x20, 0x80000018, 0x8000001f, 0x80000023}
LIMIT = (13, 0, 0)


def version(raw):
    return (raw >> 16, (raw >> 8) & 255, raw & 255)


def dotted(parts):
    return ".".join(str(p) for p in parts)


def macho(data):
    """Inspect a thin, little-endian arm64 macOS executable, not a signature verifier."""
    if len(data) < 32:
        raise ValueError("truncated Mach-O header")
    magic, cpu, subtype, kind, count, size, _, _ = struct.unpack_from("<8I", data)
    if (magic, cpu, subtype & 0xffffff, kind) != (0xfeedfacf, 0x100000c, 0, 2):
        raise ValueError("expected thin arm64 Mach-O executable")
    end = 32 + size
    if end > len(data) or count > size // 8 or count == 0:
        raise ValueError("invalid Mach-O command bounds")
    offset = 32
    build = None
    signature = None
    libraries = []
    for _ in range(count):
        if offset + 8 > end:
            raise ValueError("truncated load command")
        cmd, length = struct.unpack_from("<II", data, offset)
        if length < 8 or length % 8 or offset + length > end:
            raise ValueError("invalid load command size")
        if cmd == 0x32:  # LC_BUILD_VERSION
            if length < 24 or build is not None:
                raise ValueError("invalid or duplicate build version")
            system, minos, sdk, tools = struct.unpack_from("<4I", data, offset + 8)
            if system != 1 or length != 24 + 8 * tools:
                raise ValueError("not a macOS build version")
            minimum, sdk = version(minos), version(sdk)
            if not (11, 0, 0) <= minimum <= LIMIT or sdk < minimum:
                raise ValueError("Mach-O deployment target outside development contract")
            build = {"minimum_os": dotted(minimum), "sdk": dotted(sdk)}
        elif cmd == 0x24:  # old macOS LC_VERSION_MIN_MACOSX
            raise ValueError("require explicit modern LC_BUILD_VERSION")
        elif cmd in DYLIB_COMMANDS:
            if length < 24:
                raise ValueError("truncated dylib command")
            start = struct.unpack_from("<I", data, offset + 8)[0]
            if not 24 <= start < length:
                raise ValueError("invalid dylib path offset")
            path, sep, _ = data[offset + start:offset + length].partition(b"\0")
            if not sep:
                raise ValueError("unterminated dylib path")
            path = path.decode("utf-8")
            if (not path.startswith(("/usr/lib/", "/System/Library/"))
                    or any(p in ("", ".", "..") for p in path[1:].split("/"))):
                raise ValueError(f"non-system dylib is not bundled: {path}")
            libraries.append(path)
        elif cmd == 0x8000001c:  # LC_RPATH
            raise ValueError("unexpected runtime search path; no private dylibs supported")
        elif cmd == 0x1d:  # LC_CODE_SIGNATURE
            if length != 16 or signature is not None:
                raise ValueError("invalid or duplicate signature command")
            start, length_data = struct.unpack_from("<II", data, offset + 8)
            if start < end or length_data < 12 or start + length_data > len(data):
                raise ValueError("invalid embedded signature bounds")
            magic, total, entries = struct.unpack_from(">3I", data, start)
            if magic != 0xfade0cc0 or not 12 + entries * 8 <= total <= length_data:
                raise ValueError("invalid embedded signature container")
            signature = {"offset": start, "bytes": length_data}
        offset += length
    if offset != end or build is None or signature is None:
        raise ValueError("missing explicit macOS target or embedded signature")
    return {"architecture": "arm64", **build,
            "system_dylibs": sorted(set(libraries)), "signature": signature}


def info_plist(release):
    core = version_core(release)
    result = {
        "CFBundleName": "Dual", "CFBundleDisplayName": "Dual",
        "CFBundleIdentifier": BUNDLE_ID, "CFBundleExecutable": "dual-client",
        "CFBundlePackageType": "APPL", "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleShortVersionString": core, "CFBundleVersion": "1",
        "CFBundleSupportedPlatforms": ["MacOSX"], "LSMinimumSystemVersion": MINIMUM,
        "NSHighResolutionCapable": True,
    }
    # Keep Apple's short version numeric. Preserve the full SemVer identity
    # in a project-owned plist key for prereleases; stable legacy plists remain
    # unchanged. BUILD.json and archive names always retain the full version.
    if core != release:
        result["DualDevelopmentVersion"] = release
    return result


def write_bundle(path, name, files):
    import gzip
    with path.open("wb") as stream, gzip.GzipFile(filename="", fileobj=stream, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w") as archive:
            for relative, data in sorted(files.items()):
                member = tarfile.TarInfo(f"{name}/{relative}")
                member.size = len(data)
                member.mode = 0o755 if relative in BINARIES else 0o644
                archive.addfile(member, io.BytesIO(data))


def read_bundle(path, name):
    expected = {f"{name}/{p}" for p in (*PAYLOAD, "BUILD.json")}
    files = {}
    with tarfile.open(path, "r:gz") as archive:
        for m in archive:
            if m.name not in expected or m.name in files or not m.isfile():
                raise ValueError(f"unexpected or duplicate bundle member: {m.name}")
            relative = m.name[len(name) + 1:]
            if m.mode != (0o755 if relative in BINARIES else 0o644) or m.size > 128 * 1024 * 1024:
                raise ValueError(f"invalid bundle member mode/size: {m.name}")
            files[m.name] = archive.extractfile(m).read()
    if set(files) != expected:
        raise ValueError("bundle member set mismatch")
    return {p[len(name) + 1:]: data for p, data in files.items()}


def native_host():
    if platform.system() != "Darwin" or platform.machine() != "arm64":
        raise ValueError("native Apple Silicon macOS is required")
    # Reject unknown host version or hosts older than the chosen candidate.
    os_version = platform.mac_ver()[0].split(".")
    if not os_version or not all(p.isdecimal() for p in os_version):
        raise ValueError("unknown macOS host version")
    if tuple(map(int, (os_version + ["0"])[:2])) < (13, 0):
        raise ValueError("macOS 13.0 or later build host required")


def signature_check(app):
    """Native cryptographic check of local ad-hoc signing, never Developer ID trust."""
    subprocess.run(["plutil", "-lint", str(app / "Contents/Info.plist")], check=True)
    subprocess.run(["codesign", "--verify", "--deep", "--strict", "--verbose=2", str(app)], check=True)
    for path in (app, app / "Contents/MacOS/dual-relay"):
        result = subprocess.run(["codesign", "-d", "--verbose=4", str(path)],
                                check=True, capture_output=True, text=True)
        if not re.search(r"^Signature=adhoc$", result.stderr + result.stdout, re.M):
            raise ValueError("expected local ad-hoc signature")
    subprocess.run(["codesign", "--verify", "--strict", str(app / "Contents/MacOS/dual-relay")], check=True)


def checksums(directory):
    records = {}
    for line in (directory / "SHA256SUMS").read_text(encoding="ascii").splitlines():
        m = re.fullmatch(r"([0-9a-f]{64})  ([A-Za-z0-9._-]+)", line)
        if not m or m[2] in records:
            raise ValueError("malformed or duplicate checksum")
        records[m[2]] = m[1]
    names = [n for n in records if n.endswith(".tar.gz") and not n.endswith("-source.tar.gz")]
    if len(names) != 1 or len(records) != 2:
        raise ValueError("expected two development archives")
    name = names[0].removesuffix(".tar.gz")
    source = name + "-source.tar.gz"
    if not NAME.fullmatch(name) or set(records) != {names[0], source}:
        raise ValueError("invalid archive identity")
    for filename, digest in records.items():
        if native.digest((directory / filename).read_bytes()) != digest:
            raise ValueError(f"archive checksum mismatch: {filename}")
    return name, records


def verify(directory, expected_revision, native_check=False):
    """Verify structure/hashes; native_check additionally verifies actual code signatures."""
    directory = Path(directory)
    if not re.fullmatch(native.SHA, expected_revision):
        raise ValueError("expected a full commit SHA")
    if native_check:
        native_host()
    name, sums = checksums(directory)
    version_match = NAME.fullmatch(name)
    bundle, source = name + ".tar.gz", name + "-source.tar.gz"
    files = read_bundle(directory / bundle, name)
    info = json.loads(files.pop("BUILD.json"))
    if (info["schema"] != 1 or info["kind"] != "development"
            or info["target"] != TARGET or info["deployment_target"] != MINIMUM
            or info["version"] != version_match[1] or info["revision"] != expected_revision
            or expected_revision[:12] != version_match[2] or not re.fullmatch(native.SHA, info["tree"])
            or not native.HEX.fullmatch(info["cargo_lock_sha256"])
            or info["source_archive"] != {"name": source, "sha256": sums[source]}
            or info["publication_authorized"] is not False or info["license_audit"] != "pending"
            or info["signing"] != "ad-hoc-local-only" or info["notarized"] is not False
            or info["runtime_verified"] is not False or set(info["files"]) != set(PAYLOAD)):
        raise ValueError("invalid build metadata")
    for path, data in files.items():
        if info["files"][path] != {"sha256": native.digest(data), "bytes": len(data)}:
            raise ValueError(f"payload checksum mismatch: {path}")
    if plistlib.loads(files[PLIST]) != info_plist(info["version"]):
        raise ValueError("Info.plist contract mismatch")
    if not isinstance(plistlib.loads(files[SEAL]), dict):
        raise ValueError("invalid CodeResources plist")
    actual = {p: macho(files[p]) for p in BINARIES}
    if actual != info["macho"]:
        raise ValueError("Mach-O metadata mismatch")
    import gzip
    raw = gzip.decompress((directory / source).read_bytes())
    rev = subprocess.check_output(["git", "get-tar-commit-id"], input=raw).decode().strip()
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
        if rev != expected_revision or native.source_tree(archive) != info["tree"]:
            raise ValueError("source commit/tree mismatch")
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
        for path, digest in (
            ("Cargo.lock", info["cargo_lock_sha256"]),
            ("LICENSE", native.digest(files[RESOURCES[0]])),
            ("docs/MACOS_RUN.md", native.digest(files[RESOURCES[1]])),
        ):
            member = archive.getmember(path)
            if not member.isfile() or native.digest(archive.extractfile(member).read()) != digest:
                raise ValueError(f"source payload mismatch: {path}")
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
        native.verify_source_version(archive, info["version"])
    if native_check:
        # Re-create the exact verified file set in a fresh directory. Do not
        # trust an installed bundle or execute an arbitrary archived member.
        with tempfile.TemporaryDirectory(prefix="dual-macos-verify-") as tmp:
            root = Path(tmp)
            for path, data in files.items():
                if not path.startswith("Dual.app/"):
                    continue
                file = root / path
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_bytes(data)
                file.chmod(0o755 if path in BINARIES else 0o644)
            signature_check(root / "Dual.app")
    return info


def build(revision, out, offline=False):
    native_host()
    out = Path(out).absolute()
    if out.exists() or out.is_symlink():
        raise ValueError("output already exists")
    commit = native.run(["git", "rev-parse", "--verify", "--end-of-options", revision + "^{commit}"]).strip()
    tree = native.run(["git", "rev-parse", commit + "^{tree}"]).strip()
    raw = native.run(["git", "archive", "--format=tar", commit], binary=True)
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
        if native.source_tree(archive) != tree:
            raise ValueError("source tree mismatch")
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".dual-macos-", dir=out.parent) as tmp:
        temp = Path(tmp)
        source = temp / "source"
        source.mkdir()
        with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
            archive.extractall(source, filter="data")
        rustc = native.run(["rustc", "-vV"], source)
        if f"host: {TARGET}" not in rustc.splitlines():
            raise ValueError("native Apple Silicon Rust host required")
        sdk = native.run(["xcrun", "--sdk", "macosx", "--show-sdk-path"], source).strip()
        sdk_version = native.run(["xcrun", "--sdk", "macosx", "--show-sdk-version"], source).strip()
        linker = native.run(["xcrun", "--sdk", "macosx", "--find", "clang"], source).strip()
        env = {**os.environ, "MACOSX_DEPLOYMENT_TARGET": MINIMUM, "SDKROOT": sdk,
               "CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER": linker}
        flags = ["--locked"] + (["--offline"] if offline else [])
        def capture(args):
            return subprocess.check_output(args, cwd=source, env=env, text=True)
        lock = (source / "Cargo.lock").read_bytes()
        metadata = json.loads(capture([
            "cargo", "metadata", *flags, "--format-version", "1", "--filter-platform", TARGET
        ]))
        members = set(metadata["workspace_members"])
        packages = {p["name"]: p["version"] for p in metadata["packages"] if p["id"] in members}
        release = validate(packages, tomllib.loads(lock.decode())["package"],
                           (source / "CHANGELOG.md").read_text(encoding="utf-8"))
        name = f"dual-dev-v{release}-{commit[:12]}-macos-arm64"
        if not NAME.fullmatch(name):
            raise ValueError("development version unsupported")
        target = temp / "target"
        command = ["cargo", "build", *flags, "--release", "--target", TARGET,
                   "--target-dir", str(target), "-p", "dual-client", "-p", "dual-relay"]
        subprocess.run(command, cwd=source, env=env, check=True)
        if (source / "Cargo.lock").read_bytes() != lock:
            raise ValueError("lockfile changed")
        stage = temp / "stage"
        app = stage / "Dual.app"
        for relative in BINARIES:
            dest = stage / relative
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(target / TARGET / "release" / dest.name, dest)
            dest.chmod(0o755)
        (stage / PLIST).write_bytes(plistlib.dumps(info_plist(release), sort_keys=True))
        for relative, original in zip(RESOURCES, ("LICENSE", "docs/MACOS_RUN.md")):
            dest = stage / relative
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes((source / original).read_bytes())
        # Local ad-hoc only. Sign nested helper before sealing outer app.
        for path in (stage / BINARIES[1], app):
            subprocess.run(["codesign", "--force", "--sign", "-", "--timestamp=none", str(path)], check=True)
        signature_check(app)
        actual_paths = {p.relative_to(stage).as_posix() for p in app.rglob("*") if p.is_file()}
        if actual_paths != set(PAYLOAD) - {"DEPENDENCIES.json"} or any(p.is_symlink() for p in app.rglob("*")):
            raise ValueError("unexpected signed App Bundle contents")
        files = {p: (stage / p).read_bytes() for p in PAYLOAD if p != "DEPENDENCIES.json"}
        files["DEPENDENCIES.json"] = native.json_bytes(sorted(
            ({k: p[k] for k in ("name", "version", "source", "license", "license_file")}
             for p in metadata["packages"] if p["id"] not in members),
            key=lambda p: (p["name"], p["version"], p["source"] or ""),
        ))
        delivery = temp / "delivery"
        delivery.mkdir()
        source_name, bundle_name = name + "-source.tar.gz", name + ".tar.gz"
        native.write_gzip(delivery / source_name, raw)
        info = {
            "schema": 1, "kind": "development", "version": release, "revision": commit, "tree": tree,
            "target": TARGET, "deployment_target": MINIMUM, "rustc": rustc.strip(),
            "cargo": capture(["cargo", "--version"]).strip(),
            "macos_build_host": capture(["sw_vers"]).strip(), "sdk_version": sdk_version,
            "clang": capture([linker, "--version"]).strip(),
            "cargo_lock_sha256": native.digest(lock),
            "source_archive": {"name": source_name, "sha256": native.digest((delivery / source_name).read_bytes())},
            "macho": {p: macho(files[p]) for p in BINARIES},
            "files": {p: {"sha256": native.digest(b), "bytes": len(b)} for p, b in files.items()},
            "signing": "ad-hoc-local-only", "notarized": False, "runtime_verified": False,
            "license_audit": "pending", "publication_authorized": False,
        }
        files["BUILD.json"] = native.json_bytes(info)
        write_bundle(delivery / bundle_name, name, files)
        (delivery / "SHA256SUMS").write_text("".join(
            f"{native.digest((delivery / n).read_bytes())}  {n}\n"
            for n in sorted((bundle_name, source_name))), encoding="ascii")
        verify(delivery, commit, native_check=True)
        if out.exists() or out.is_symlink():
            raise ValueError("output appeared during build")
        delivery.rename(out)
    return info


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    make = sub.add_parser("build")
    make.add_argument("--revision", default="HEAD")
    make.add_argument("--out", type=Path, required=True)
    make.add_argument("--offline", action="store_true")
    check = sub.add_parser("verify")
    check.add_argument("directory", type=Path)
    check.add_argument("--expected-revision", required=True)
    check.add_argument("--native", action="store_true")
    args = parser.parse_args()
    try:
        if args.command == "build":
            info = build(args.revision, args.out, args.offline)
            level = "Native ad-hoc signature and structural verification"
        else:
            info = verify(args.directory, args.expected_revision, args.native)
            level = "Native ad-hoc signature and structural verification" if args.native else "Structural verification only"
    except (ValueError, OSError, KeyError, TypeError, tarfile.TarError, plistlib.InvalidFileException,
            subprocess.CalledProcessError) as error:
        parser.exit(1, f"macOS development bundle rejected: {error}\n")
    print(f"{level}: {info['revision']} {TARGET}")
    print("No notarization, runtime acceptance, or publication authorization.")


if __name__ == "__main__":
    main()
