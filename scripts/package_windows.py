#!/usr/bin/env python3
"""Build and verify an unpublished native Windows x64 portable development bundle."""
import argparse
import gzip
import io
import json
import os
import platform
import re
import shutil
import stat
import struct
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile
from pathlib import Path

import package_native as native
from check_release import validate

TARGET = "x86_64-pc-windows-msvc"
NAME = re.compile(rf"dual-dev-v({native.VERSION})-([0-9a-f]{{12}})-windows-x64-msvc")
BINARIES = ("bin/dual-client.exe", "bin/dual-relay.exe")
PAYLOAD = (*BINARIES, "LICENSE", "RUN.md", "DEPENDENCIES.json")
MAX_MEMBER = 128 * 1024 * 1024
# Conservative candidate runtime DLL set. A new dependency requires review;
# this list is not proof that a DLL exists or is loadable on a particular PC.
SYSTEM_DLLS = frozenset("""
advapi32 avrt bcrypt bcryptprimitives cabinet cfgmgr32 combase comctl32 comdlg32
crypt32 cryptbase d3d9 d3d11 d3d12 dbghelp dinput8 dnsapi dsound dwmapi dxgi
gdi32 gdi32full hid imm32 iphlpapi kernel32 kernelbase mmdevapi msacm32
msvcrt ncrypt ntdll ole32 oleaut32 opengl32 powrprof propsys psapi rpcrt4
secur32 setupapi shcore shell32 shlwapi ucrtbase user32 userenv version winhttp
wininet winmm winspool wintrust ws2_32 wtsapi32 xinput1_4
""".split())
API_SET = re.compile(r"(?:api|ext)-ms-win-[a-z0-9-]+\.dll")
DLL_NAME = re.compile(r"[a-z0-9_.-]+\.dll")


def pe(data):
    """Bounded PE32+ structural inspection, not a Windows loader or signature check."""
    def unpack(fmt, at):
        if at < 0 or at + struct.calcsize(fmt) > len(data):
            raise ValueError("truncated PE field")
        return struct.unpack_from(fmt, data, at)

    if len(data) < 64 or data[:2] != b"MZ":
        raise ValueError("expected DOS/PE header")
    header, = unpack("<I", 0x3c)
    if header < 64 or data[header:header + 4] != b"PE\0\0":
        raise ValueError("invalid PE signature")
    machine, count, _, _, _, opt_size, flags = unpack("<HHIIIHH", header + 4)
    if machine != 0x8664 or not 1 <= count <= 96 or not flags & 2 or flags & 0x2000:
        raise ValueError("expected x64 executable image, not object or DLL")
    opt = header + 24
    end = opt + opt_size
    if opt_size < 112 or end + count * 40 > len(data) or unpack("<H", opt)[0] != 0x20b:
        raise ValueError("expected bounded PE32+ optional header")
    entry, = unpack("<I", opt + 16)
    image_base, = unpack("<Q", opt + 24)
    os_major, os_minor = unpack("<HH", opt + 40)
    sub_major, sub_minor = unpack("<HH", opt + 48)
    image_size, headers_size = unpack("<II", opt + 56)
    subsystem, characteristics = unpack("<HH", opt + 68)
    directories, = unpack("<I", opt + 108)
    if (not entry or subsystem not in (2, 3) or headers_size < end + count * 40
            or headers_size > len(data) or image_size < headers_size
            or directories > min(16, (opt_size - 112) // 8)):
        raise ValueError("invalid executable entry, subsystem or directory layout")
    sections = []
    for i in range(count):
        pos = end + i * 40
        virtual_size, address, raw_size, raw_at = unpack("<4I", pos + 8)
        section_flags, = unpack("<I", pos + 36)
        span = max(virtual_size, raw_size)
        if not span or address < headers_size or address + span > image_size:
            raise ValueError("invalid section virtual range")
        if raw_size and (raw_at < headers_size or raw_at + raw_size > len(data)):
            raise ValueError("invalid section file range")
        for a, size, r, n, _ in sections:
            if address < a + size and a < address + span:
                raise ValueError("overlapping section RVAs")
            if raw_size and n and raw_at < r + n and r < raw_at + raw_size:
                raise ValueError("overlapping section file ranges")
        sections.append((address, span, raw_at, raw_size, section_flags))

    def locate(rva, length):
        if not rva or length <= 0:
            raise ValueError("invalid PE RVA")
        for address, span, raw_at, raw_size, _ in sections:
            delta = rva - address
            if 0 <= delta and delta + length <= min(span, raw_size):
                return raw_at + delta, raw_size - delta
        raise ValueError("RVA is not backed by section file bytes")

    locate(entry, 1)
    if not any(a <= entry < a + size and f & 0x20000000 for a, size, _, _, f in sections):
        raise ValueError("entry point is not executable")

    def directory(index):
        if index >= directories:
            return 0, 0
        rva, size = unpack("<II", opt + 112 + index * 8)
        if bool(rva) != bool(size):
            raise ValueError("inconsistent PE data directory")
        return rva, size

    def dll_at(rva):
        at, available = locate(rva, 1)
        name, sep, _ = data[at:at + min(available, 256)].partition(b"\0")
        if not sep:
            raise ValueError("unterminated import name")
        name = name.decode("ascii").lower()
        if not DLL_NAME.fullmatch(name):
            raise ValueError(f"invalid import DLL name: {name}")
        if name.removesuffix(".dll") not in SYSTEM_DLLS and not API_SET.fullmatch(name):
            raise ValueError(f"unbundled or unreviewed import DLL: {name}")
        return name

    def imports(index, width, delayed=False):
        rva, size = directory(index)
        if not size:
            return []
        if size < width or size > 1024 * 1024:
            raise ValueError("invalid import table size")
        at, _ = locate(rva, size)
        result = []
        for p in range(at, at + size - width + 1, width):
            values = unpack("<" + "I" * (width // 4), p)
            if not any(values):
                return sorted(set(result))
            if delayed:
                # Modern PE32+ delay descriptors use RVAs; reject old VA form.
                if values[0] != 1:
                    raise ValueError("unsupported delay-import descriptor")
                name_rva = values[1]
            else:
                name_rva = values[3]
            result.append(dll_at(name_rva))
        raise ValueError("unterminated import descriptor table")

    direct, delayed = imports(1, 20), imports(13, 32, True)
    # An Authenticode security directory is a file offset rather than an RVA.
    # This development contract is explicitly unsigned.
    if directory(4) != (0, 0):
        raise ValueError("unexpected certificate table in unsigned development image")
    return {"architecture": "x86_64", "format": "PE32+", "subsystem": subsystem,
            "os_header_version": f"{os_major}.{os_minor}",
            "subsystem_header_version": f"{sub_major}.{sub_minor}",
            "image_base": image_base, "dll_characteristics": characteristics,
            "imports": direct, "delay_imports": delayed, "authenticode_present": False}


def binary_facts(files):
    result = {p: pe(files[p]) for p in BINARIES}
    if result[BINARIES[1]]["subsystem"] != 3:
        raise ValueError("Relay requires a console subsystem")
    return result


def write_bundle(path, name, files):
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for relative, data in sorted(files.items()):
            member = zipfile.ZipInfo(f"{name}/{relative}", (1980, 1, 1, 0, 0, 0))
            member.create_system = 3
            member.external_attr = (stat.S_IFREG | 0o644) << 16
            member.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(member, data)


def read_bundle(path, name):
    expected = {f"{name}/{p}" for p in (*PAYLOAD, "BUILD.json")}
    files = {}
    with zipfile.ZipFile(path) as archive:
        for member in archive.infolist():
            if (member.filename not in expected or member.filename in files
                    or member.is_dir() or stat.S_IFMT(member.external_attr >> 16) != stat.S_IFREG
                    or member.file_size > MAX_MEMBER or member.flag_bits & 1):
                raise ValueError(f"invalid, duplicate or unexpected ZIP member: {member.filename}")
            files[member.filename] = archive.read(member)
    if set(files) != expected:
        raise ValueError("bundle member set mismatch")
    return {p[len(name) + 1:]: data for p, data in files.items()}


def checksums(directory):
    records = {}
    for line in (directory / "SHA256SUMS").read_text(encoding="ascii").splitlines():
        m = re.fullmatch(r"([0-9a-f]{64})  ([A-Za-z0-9._-]+)", line)
        if not m or m[2] in records:
            raise ValueError("invalid or duplicate checksum")
        records[m[2]] = m[1]
    bundles = [p for p in records if p.endswith(".zip")]
    if len(bundles) != 1:
        raise ValueError("expected one binary ZIP")
    name = bundles[0].removesuffix(".zip")
    source = name + "-source.tar.gz"
    if not NAME.fullmatch(name) or set(records) != {bundles[0], source}:
        raise ValueError("invalid archive identity")
    for filename, digest in records.items():
        if native.digest((directory / filename).read_bytes()) != digest:
            raise ValueError(f"archive checksum mismatch: {filename}")
    return name, records


def verify(directory, expected_revision):
    directory = Path(directory)
    if not re.fullmatch(native.SHA, expected_revision):
        raise ValueError("expected full Git revision")
    name, sums = checksums(directory)
    source = name + "-source.tar.gz"
    match = NAME.fullmatch(name)
    files = read_bundle(directory / (name + ".zip"), name)
    info = json.loads(files.pop("BUILD.json"))
    if (info["schema"] != 1 or info["kind"] != "development"
            or info["target"] != TARGET or info["version"] != match[1]
            or info["revision"] != expected_revision or match[2] != expected_revision[:12]
            or not re.fullmatch(native.SHA, info["tree"])
            or not native.HEX.fullmatch(info["cargo_lock_sha256"])
            or info["source_archive"] != {"name": source, "sha256": sums[source]}
            or info["signing"] != "unsigned-development"
            or info["crt_policy"] != "static-msvc"
            or info["runtime_verified"] is not False or info["publication_authorized"] is not False
            or info["license_audit"] != "pending" or set(info["files"]) != set(PAYLOAD)):
        raise ValueError("invalid development build metadata")
    for p, data in files.items():
        if info["files"][p] != {"sha256": native.digest(data), "bytes": len(data)}:
            raise ValueError(f"payload checksum mismatch: {p}")
    if info["pe"] != binary_facts(files):
        raise ValueError("PE metadata mismatch")
    raw = gzip.decompress((directory / source).read_bytes())
    revision = subprocess.check_output(["git", "get-tar-commit-id"], input=raw).decode().strip()
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
        if revision != expected_revision or native.source_tree(archive) != info["tree"]:
            raise ValueError("source commit/tree mismatch")
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
        for p, digest in (("Cargo.lock", info["cargo_lock_sha256"]),
                          ("LICENSE", native.digest(files["LICENSE"])),
                          ("docs/WINDOWS_RUN.md", native.digest(files["RUN.md"]))):
            member = archive.getmember(p)
            if not member.isfile() or native.digest(archive.extractfile(member).read()) != digest:
                raise ValueError(f"source payload mismatch: {p}")
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
        native.verify_source_version(archive, info["version"])
    return info


def native_host():
    if platform.system() != "Windows" or platform.machine().lower() not in ("amd64", "x86_64"):
        raise ValueError("native Windows x64 is required")
    # A process architecture string alone can report x64 under emulation.
    # The chosen native Windows 11 acceptance path must run on native x64.
    import ctypes
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.GetCurrentProcess.restype = ctypes.c_void_p
    check = kernel.IsWow64Process2
    check.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_ushort), ctypes.POINTER(ctypes.c_ushort)]
    check.restype = ctypes.c_int
    process, machine = ctypes.c_ushort(), ctypes.c_ushort()
    if not check(kernel.GetCurrentProcess(), ctypes.byref(process), ctypes.byref(machine)):
        raise OSError(ctypes.get_last_error(), "IsWow64Process2 failed")
    if process.value != 0 or machine.value != 0x8664:
        raise ValueError("native Windows x64 is required; emulation is not accepted")


def build(revision, out, offline=False):
    native_host()
    out = Path(out).absolute()
    if out.exists() or out.is_symlink():
        raise ValueError("output already exists")
    # Explicit developer shell. No implicit GNU linker or unknown SDK fallback.
    if os.environ.get("VSCMD_ARG_TGT_ARCH", "").lower() != "x64":
        raise ValueError("use an x64 Visual Studio Developer Command Prompt")
    linker = shutil.which("link.exe")
    compiler = shutil.which("cl.exe")
    sdk = os.environ.get("WindowsSDKVersion", "").strip("\\/")
    if not linker or not compiler or not sdk:
        raise ValueError("MSVC C++ Build Tools and Windows SDK required")
    commit = native.run(["git", "rev-parse", "--verify", "--end-of-options", revision + "^{commit}"]).strip()
    tree = native.run(["git", "rev-parse", commit + "^{tree}"]).strip()
    raw = native.run(["git", "archive", "--format=tar", commit], binary=True)
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
        if native.source_tree(archive) != tree:
            raise ValueError("source tree mismatch")
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".dual-windows-", dir=out.parent) as tmp:
        temp = Path(tmp)
        source = temp / "source"
        source.mkdir()
        with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
            archive.extractall(source, filter="data")
        rustc = native.run(["rustc", "-vV"], source)
        if f"host: {TARGET}" not in rustc.splitlines():
            raise ValueError("native Windows MSVC Rust host required")
        # Override ambient rustflags for this explicit development contract.
        env = dict(os.environ)
        env.pop("RUSTFLAGS", None)
        env["CARGO_ENCODED_RUSTFLAGS"] = "-C\x1ftarget-feature=+crt-static"
        env["CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER"] = linker
        flags = ["--locked"] + (["--offline"] if offline else [])

        def capture(args):
            return subprocess.check_output(args, cwd=source, env=env, text=True)

        lock = (source / "Cargo.lock").read_bytes()
        metadata = json.loads(capture(["cargo", "metadata", *flags, "--format-version", "1",
                                       "--filter-platform", TARGET]))
        members = set(metadata["workspace_members"])
        packages = {p["name"]: p["version"] for p in metadata["packages"] if p["id"] in members}
        release = validate(packages, tomllib.loads(lock.decode())["package"],
                           (source / "CHANGELOG.md").read_text(encoding="utf-8"))
        name = f"dual-dev-v{release}-{commit[:12]}-windows-x64-msvc"
        if not NAME.fullmatch(name):
            raise ValueError("development version unsupported")
        target = temp / "target"
        command = ["cargo", "build", *flags, "--release", "--target", TARGET,
                   "--target-dir", str(target), "-p", "dual-client", "-p", "dual-relay"]
        subprocess.run(command, cwd=source, env=env, check=True)
        if (source / "Cargo.lock").read_bytes() != lock:
            raise ValueError("lockfile changed during build")
        files = {p: (target / TARGET / "release" / Path(p).name).read_bytes() for p in BINARIES}
        files["LICENSE"] = (source / "LICENSE").read_bytes()
        files["RUN.md"] = (source / "docs/WINDOWS_RUN.md").read_bytes()
        files["DEPENDENCIES.json"] = native.json_bytes(sorted(
            ({k: p[k] for k in ("name", "version", "source", "license", "license_file")}
             for p in metadata["packages"] if p["id"] not in members),
            key=lambda p: (p["name"], p["version"], p["source"] or ""),
        ))
        delivery = temp / "delivery"
        delivery.mkdir()
        source_name, bundle_name = name + "-source.tar.gz", name + ".zip"
        native.write_gzip(delivery / source_name, raw)
        info = {
            "schema": 1, "kind": "development", "version": release, "revision": commit, "tree": tree,
            "target": TARGET, "rustc": rustc.strip(), "cargo": capture(["cargo", "--version"]).strip(),
            "windows_build_host": platform.platform(), "windows_sdk_version": sdk,
            "msvc_tools_version": os.environ.get("VCToolsVersion", "").strip(),
            "cargo_lock_sha256": native.digest(lock),
            "build_command": ["cargo", "build", *flags, "--release", "--target", TARGET,
                              "-p", "dual-client", "-p", "dual-relay"],
            "source_archive": {"name": source_name, "sha256": native.digest((delivery / source_name).read_bytes())},
            "pe": binary_facts(files),
            "files": {p: {"sha256": native.digest(b), "bytes": len(b)} for p, b in files.items()},
            "signing": "unsigned-development", "crt_policy": "static-msvc",
            "runtime_verified": False, "license_audit": "pending", "publication_authorized": False,
        }
        files["BUILD.json"] = native.json_bytes(info)
        write_bundle(delivery / bundle_name, name, files)
        (delivery / "SHA256SUMS").write_text("".join(
            f"{native.digest((delivery / n).read_bytes())}  {n}\n"
            for n in sorted((bundle_name, source_name))), encoding="ascii")
        verify(delivery, commit)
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
    args = parser.parse_args()
    try:
        info = build(args.revision, args.out, args.offline) if args.command == "build" else verify(
            args.directory, args.expected_revision)
    except (ValueError, OSError, KeyError, TypeError, zipfile.BadZipFile, tarfile.TarError,
            subprocess.CalledProcessError) as error:
        parser.exit(1, f"Windows development bundle rejected: {error}\n")
    print(f"Windows development bundle structure verified: {info['revision']} {TARGET}")
    print("No native runtime, Authenticode, or publication authorization.")


if __name__ == "__main__":
    main()
