#!/usr/bin/env bash
# Specialist acceptance only; requires a trusted, separately prepared Jammy
# runtime rootfs. Shares the host kernel, not host system libraries/network.
set -euo pipefail
if [[ $# != 4 || "$(id -u)" == 0 ]]; then
    echo "usage: $0 RUNTIME_ROOTFS VERIFIED_BUNDLE EXPECTED_SHA OUTPUT_DIR (non-root)" >&2
    exit 2
fi
repo="$(cd "$(dirname "$0")/.." && pwd)"
root="$(realpath -e "$1")"
bundle="$(realpath -e "$2")"
expected="$3"
out="$(realpath -m "$4")"
[[ "$root" != / && ! -e "$out" && ! -L "$out" ]]
case "$out/" in "$root/"*) echo "output must be outside rootfs" >&2; exit 1;; esac
for relative in work dev proc tmp usr/bin/env; do
    [[ -e "$root/$relative" && ! -L "$root/$relative" ]]
done

# Verify exact artifact identity before extracting. The caller must already
# trust the local bundle's origin; unsigned checksums cannot establish trust.
name="$(python3 -B - "$repo" "$bundle" "$expected" <<'PY'
import sys
sys.path.insert(0, sys.argv[1] + "/scripts")
import package_native
import audit_native
info = package_native.verify(sys.argv[2])
if info["revision"] != sys.argv[3]:
    raise SystemExit("unexpected commit identity")
if info.get("builder_baseline", {}).get("kind") != "ubuntu-22.04-userspace":
    raise SystemExit("not an isolated baseline bundle")
if audit_native.abi_findings(info["abi"], "2.35"):
    raise SystemExit("ABI ceiling rejected")
print(info["source_archive"]["name"].removesuffix("-source.tar.gz"))
PY
)"
mkdir -p "$out"
mkdir "$out/home" "$out/scripts" "$out/installed"
cp "$repo/scripts/smoke-online-x11.sh" "$out/scripts/"
tar -xzf "$bundle/$name.tar.gz" -C "$out/installed"
cp "$bundle/SHA256SUMS" "$out/bundle-SHA256SUMS"
uid="$(id -u)"
gid="$(id -g)"

sudo -n unshare --mount --net --propagation private bash -s -- "$root" "$out" "$uid" "$gid" "$name" <<'SH' 2>&1 | tee "$out/runtime-smoke.log"
set -euo pipefail
root=$1; work=$2; uid=$3; gid=$4; name=$5
ip link set lo up
mount --bind "$root" "$root"
mount --bind "$work" "$root/work"
mount -t tmpfs -o mode=755,size=8m tmpfs "$root/dev"
for spec in "null 1 3" "zero 1 5" "random 1 8" "urandom 1 9"; do
    read -r dev major minor <<< "$spec"
    mknod -m 666 "$root/dev/$dev" c "$major" "$minor"
done
mkdir "$root/dev/shm" "$root/dev/pts"
mount -t tmpfs -o mode=1777,size=256m tmpfs "$root/dev/shm"
mount -t devpts devpts "$root/dev/pts"
mount -t proc proc "$root/proc"
mount -t tmpfs -o mode=1777,size=512m tmpfs "$root/tmp"
# X11 requires a root-owned sticky socket directory. Prepare it before
# dropping privileges, only inside the disposable private tmpfs.
install -d -o root -g root -m 1777 "$root/tmp/.X11-unix"
mount -o remount,bind,ro "$root"
chroot --userspec="$uid:$gid" --groups="$gid" "$root" /usr/bin/env -i \
    PATH=/usr/bin:/bin HOME=/work/home LC_ALL=C \
    DUAL_SMOKE_BIN_DIR="/work/installed/$name/bin" /bin/bash -c '
set -euo pipefail
cd /work
grep -qx "ID=ubuntu" /etc/os-release
grep -qx '\''VERSION_ID="22.04"'\'' /etc/os-release
test "$(getconf GNU_LIBC_VERSION)" = "glibc 2.35"
getconf GNU_LIBC_VERSION
test -z "$(command -v cargo || true)"
test -z "$(command -v rustc || true)"
getent passwd "$(id -u)" >/dev/null
dpkg-query -W -f="\${binary:Package}\\t\${Version}\\n" | sort > /work/runtime-packages.txt
for b in dual-client dual-relay; do
    ldd "$DUAL_SMOKE_BIN_DIR/$b" | tee "/work/$b-ldd.txt"
    ! grep -q "not found" "/work/$b-ldd.txt"
done
bash /work/scripts/smoke-online-x11.sh /work/full-smoke --full-match
'
SH
printf 'Runtime evidence: %s\n' "$out"
