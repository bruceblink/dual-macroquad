"""Explicit Ubuntu 22.04 userspace builder for trusted local source.

Requires a separately prepared disposable rootfs, sudo, namespaces, pinned
Rust toolchain and registry cache. Not a hostile-code sandbox or a VM.
"""
import os
import shutil
import subprocess
from pathlib import Path

GLIBC = "2.35"
RUST_RELEASE = "1.99.1"
RUST_COMMIT = "58cf8f9c35b355199727627d07ae34a4e2846d67"
BASE_ARCHIVE = "ubuntu-base-22.04.5-base-amd64.tar.gz"
BASE_SHA256 = "242cd8898b33ea806ef5f13b1076ed7c76f9f989d18384452f7166692438ff1a"

ENTER = r'''
set -euo pipefail
root=$1; work=$2; rust=$3; uid=$4; gid=$5
shift 5
mount --bind "$root" "$root"
mount --bind "$work" "$root/work"
mount --bind "$rust" "$root/opt/rust"
mount -o remount,bind,ro "$root/opt/rust"
mount -t tmpfs -o mode=755,size=4m tmpfs "$root/dev"
mknod -m 666 "$root/dev/null" c 1 3
mknod -m 666 "$root/dev/zero" c 1 5
mknod -m 666 "$root/dev/random" c 1 8
mknod -m 666 "$root/dev/urandom" c 1 9
mount -t proc proc "$root/proc"
mount -t tmpfs -o mode=1777,size=512m tmpfs "$root/tmp"
mount -o remount,bind,ro "$root"
exec chroot --userspec="$uid:$gid" --groups="$gid" "$root" /usr/bin/env -i \
 PATH=/opt/rust/bin:/usr/bin:/bin HOME=/work CARGO_HOME=/work/cargo \
 RUSTC=/opt/rust/bin/rustc LC_ALL=C \
 /bin/sh -c 'cd /work/source; exec "$@"' dual-build "$@"
'''


def validate_facts(os_release, glibc, rustc, packages):
    if 'ID=ubuntu' not in os_release.splitlines() or 'VERSION_ID="22.04"' not in os_release.splitlines():
        raise ValueError("baseline requires Ubuntu 22.04 userspace")
    if glibc.strip() != f"glibc {GLIBC}":
        raise ValueError("baseline requires GLIBC 2.35")
    lines = rustc.splitlines()
    if (f"release: {RUST_RELEASE}" not in lines
            or f"commit-hash: {RUST_COMMIT}" not in lines
            or "host: x86_64-unknown-linux-gnu" not in lines):
        raise ValueError("baseline Rust toolchain identity mismatch")
    records = dict(line.split("\t", 1) for line in packages.splitlines())
    for key in ("libc6:amd64", "libc6-dev:amd64", "gcc", "binutils", "libasound2-dev:amd64", "pkg-config"):
        if not records.get(key):
            raise ValueError(f"baseline missing package evidence: {key}")
    if not records["libc6:amd64"].startswith("2.35-") or not records["libc6-dev:amd64"].startswith("2.35-"):
        raise ValueError("baseline libc package version mismatch")
    return records


def mapped_args(args, work):
    result = []
    for arg in args:
        value = str(arg)
        if value.startswith("/"):
            path = Path(value)
            if not path.is_relative_to(work):
                raise ValueError(f"unexpected absolute build argument: {value}")
            value = str(Path("/work") / path.relative_to(work))
        result.append(value)
    return result


class JammyBuilder:
    def __init__(self, rootfs, toolchain, registry, work):
        if os.getuid() == 0:
            raise ValueError("baseline builder must be invoked by an unprivileged user")
        self.rootfs, self.toolchain, registry, self.work = [
            Path(p).resolve(strict=True) for p in (rootfs, toolchain, registry, work)
        ]
        if self.rootfs == Path("/") or self.rootfs in self.work.parents:
            raise ValueError("use a separate disposable rootfs and host work directory")
        for relative in ("work", "opt/rust", "dev", "proc", "tmp", "usr/bin/env"):
            path = self.rootfs / relative
            if not path.exists() or path.is_symlink():
                raise ValueError(f"baseline rootfs missing ordinary path: {relative}")
        if not (self.toolchain / "bin/rustc").is_file() or not (self.toolchain / "bin/cargo").is_file():
            raise ValueError("expected extracted Rust toolchain directory")
        if registry.name != "registry":
            raise ValueError("provide Cargo registry directory, not the whole Cargo home")
        # Copy registry data only, never Cargo credentials or host config.
        (self.work / "cargo").mkdir()
        shutil.copytree(registry, self.work / "cargo/registry", symlinks=True)

    def command(self, args):
        return ["sudo", "-n", "unshare", "--mount", "--net", "--propagation", "private",
                "bash", "-c", ENTER, "dual-baseline", str(self.rootfs), str(self.work),
                str(self.toolchain), str(os.getuid()), str(os.getgid()),
                *mapped_args(args, self.work)]

    def capture(self, args):
        return subprocess.check_output(self.command(args), text=True)

    def execute(self, args):
        subprocess.run(self.command(args), check=True)

    def facts(self):
        os_release = self.capture(["sh", "-c", "cat /etc/os-release"])
        glibc = self.capture(["getconf", "GNU_LIBC_VERSION"])
        rustc = self.capture(["rustc", "-vV"])
        packages = self.capture(["dpkg-query", "-W", "-f=${binary:Package}\t${Version}\n"])
        records = validate_facts(os_release, glibc, rustc, packages)
        return {"kind": "ubuntu-22.04-userspace", "glibc": glibc.strip(),
                "os_release": os_release.strip(), "rustc": rustc.strip(),
                "gcc": self.capture(["gcc", "--version"]).splitlines()[0],
                "packages": records, "network_isolated": True,
                "base_archive_reference": {"name": BASE_ARCHIVE, "sha256": BASE_SHA256},
                "base_origin_verified_by_tool": False}
