"""Portable structural checks; no Mac SDK, network or codesign required."""
import gzip
import io
import plistlib
import struct
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import package_macos as m
import package_native as n
from test_native_package import workspace_fixture


def fake_macho(cpu=0x100000c, system=1, minos=0xd0000, libs=(), rpath=False, signed=True):
    """Synthetic load commands; these bytes are not a runnable executable."""
    commands = [struct.pack("<6I", 0x32, 24, system, minos, 0xd0000, 0)]
    for lib in libs:
        path = lib.encode() + b"\0"
        length = (24 + len(path) + 7) // 8 * 8
        commands.append(struct.pack("<6I", 0xc, length, 24, 0, 0, 0)
                        + path.ljust(length - 24, b"\0"))
    if rpath:
        commands.append(struct.pack("<4I", 0x8000001c, 16, 12, 0))
    signature = struct.pack(">3I", 0xfade0cc0, 12, 0)
    if signed:
        offset = 32 + sum(map(len, commands)) + 16
        commands.append(struct.pack("<4I", 0x1d, 16, offset, len(signature)))
    head = struct.pack("<8I", 0xfeedfacf, cpu, 0, 2, len(commands),
                       sum(map(len, commands)), 0, 0)
    return head + b"".join(commands) + (signature if signed else b"")


class MachoTests(unittest.TestCase):
    def test_thin_arm64_macos_and_system_libraries(self):
        data = fake_macho(libs=["/usr/lib/libSystem.B.dylib",
                               "/System/Library/Frameworks/Cocoa.framework/Versions/A/Cocoa"])
        info = m.macho(data)
        self.assertEqual(info["architecture"], "arm64")
        self.assertEqual(info["minimum_os"], "13.0.0")
        self.assertEqual(len(info["system_dylibs"]), 2)

    def test_wrong_arch_platform_deployment_rejected(self):
        for data in [fake_macho(cpu=0x1000007), fake_macho(system=2),
                     fake_macho(minos=0xe0000), fake_macho(minos=0xa0000)]:
            with self.subTest(data=data[:32]), self.assertRaises(ValueError):
                m.macho(data)

    def test_fat_elf_object_and_truncated_rejected(self):
        for data in [b"\xca\xfe\xba\xbe" + b"\0"*64, b"\x7fELF" + b"\0"*64,
                     fake_macho()[:20], fake_macho()[:-1]]:
            with self.subTest(data=data[:12]), self.assertRaises(ValueError):
                m.macho(data)
        data = bytearray(fake_macho())
        struct.pack_into("<I", data, 12, 1)
        with self.assertRaises(ValueError):
            m.macho(data)

    def test_bad_load_command_bounds_and_missing_signature(self):
        data = bytearray(fake_macho())
        struct.pack_into("<I", data, 36, 0)
        for bad in (bytes(data), fake_macho(signed=False)):
            with self.assertRaises(ValueError):
                m.macho(bad)

    def test_external_dylibs_and_rpath_rejected(self):
        for data in [fake_macho(libs=[lib]) for lib in
                     ("@rpath/libfoo.dylib", "/opt/homebrew/lib/libfoo.dylib",
                      "/usr/lib/../local/libfoo.dylib", "/System/Library//libfoo.dylib")]:
            with self.assertRaises(ValueError):
                m.macho(data)
        with self.assertRaisesRegex(ValueError, "runtime search path"):
            m.macho(fake_macho(rpath=True))

    def test_unterminated_dylib_path_rejected(self):
        data = bytearray(fake_macho(libs=["/usr/lib/libSystem.B.dylib"]))
        start = 32 + 24
        length = struct.unpack_from("<I", data, start + 4)[0]
        data[start + 24:start + length] = b"A"*(length - 24)
        with self.assertRaisesRegex(ValueError, "unterminated"):
            m.macho(data)


class BundleTests(unittest.TestCase):
    version = "0.1.0"

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.repo = self.root / "repo"
        self.repo.mkdir()
        self.out = self.root / "out"
        self.out.mkdir()
        subprocess.run(["git", "init", "-q", str(self.repo)], check=True)
        (self.repo / "docs").mkdir()
        (self.repo / "docs/MACOS_RUN.md").write_text("fixture run\n")
        workspace_fixture(self.repo, self.version)
        (self.repo / "LICENSE").write_text("fixture license\n")
        subprocess.run(["git", "add", "."], cwd=self.repo, check=True)
        subprocess.run(["git", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                        "-c", "commit.gpgsign=false", "commit", "-qm", "fixture"],
                       cwd=self.repo, check=True)
        self.revision = n.run(["git", "rev-parse", "HEAD"], self.repo).strip()
        self.tree = n.run(["git", "rev-parse", "HEAD^{tree}"], self.repo).strip()
        self.name = f"dual-dev-v{self.version}-{self.revision[:12]}-macos-arm64"
        self.bundle = self.out / (self.name + ".tar.gz")
        self.source = self.out / (self.name + "-source.tar.gz")
        n.write_gzip(self.source, n.run(["git", "archive", "--format=tar", "HEAD"],
                                        self.repo, binary=True))
        self.files = {**{p: fake_macho() for p in m.BINARIES},
                      m.PLIST: plistlib.dumps(m.info_plist(self.version)),
                      m.RESOURCES[0]: (self.repo / "LICENSE").read_bytes(),
                      m.RESOURCES[1]: (self.repo / "docs/MACOS_RUN.md").read_bytes(),
                      m.SEAL: plistlib.dumps({"files2": {}}),
                      "DEPENDENCIES.json": b"[]\n"}
        self.info = {
            "schema": 1, "kind": "development", "version": self.version, "revision": self.revision,
            "tree": self.tree, "target": m.TARGET, "deployment_target": m.MINIMUM,
            "cargo_lock_sha256": n.digest((self.repo / "Cargo.lock").read_bytes()),
            "source_archive": {"name": self.source.name, "sha256": n.digest(self.source.read_bytes())},
            "macho": {p: m.macho(self.files[p]) for p in m.BINARIES},
            "signing": "ad-hoc-local-only", "notarized": False, "runtime_verified": False,
            "license_audit": "pending", "publication_authorized": False,
        }
        self.repack(refresh=True)

    def sums(self):
        (self.out / "SHA256SUMS").write_text("".join(
            f"{n.digest(p.read_bytes())}  {p.name}\n" for p in (self.bundle, self.source)
        ), encoding="ascii")

    def repack(self, refresh=False):
        if refresh:
            self.info["files"] = {p: {"sha256": n.digest(b), "bytes": len(b)}
                                  for p, b in self.files.items()}
        m.write_bundle(self.bundle, self.name, {**self.files, "BUILD.json": n.json_bytes(self.info)})
        self.sums()

    def test_prerelease_archive_plist_and_renamed_version(self):
        self.version = "0.1.0-preview.1"
        self.setUp()
        plist = plistlib.loads(self.files[m.PLIST])
        self.assertEqual(plist["CFBundleShortVersionString"], "0.1.0")
        self.assertEqual(plist["DualDevelopmentVersion"], self.version)
        self.assertEqual(m.verify(self.out, self.revision)["version"], self.version)
        old_bundle, old_source = self.bundle, self.source
        self.name = self.name.replace("preview.1", "preview.2")
        self.bundle = self.out / (self.name + ".tar.gz")
        self.source = self.out / (self.name + "-source.tar.gz")
        old_source.rename(self.source)
        old_bundle.unlink()
        self.info["version"] = "0.1.0-preview.2"
        self.info["source_archive"]["name"] = self.source.name
        self.files[m.PLIST] = plistlib.dumps(m.info_plist(self.info["version"]))
        self.repack(refresh=True)
        with self.assertRaisesRegex(ValueError, "source workspace version mismatch"):
            m.verify(self.out, self.revision)

    def test_valid_structure_and_normalized_archive(self):
        before = self.bundle.read_bytes()
        self.repack()
        self.assertEqual(self.bundle.read_bytes(), before)
        self.assertEqual(m.verify(self.out, self.revision), self.info)

    def test_expected_revision_and_source_tree(self):
        with self.assertRaises(ValueError):
            m.verify(self.out, "0" * 40)
        self.info["tree"] = "0" * 40
        self.repack()
        with self.assertRaisesRegex(ValueError, "source commit/tree"):
            m.verify(self.out, self.revision)

    def test_outer_and_inner_corruption(self):
        self.bundle.write_bytes(self.bundle.read_bytes() + b"bad")
        with self.assertRaisesRegex(ValueError, "archive checksum"):
            m.verify(self.out, self.revision)
        self.files[m.RESOURCES[1]] = b"changed"
        self.repack()
        with self.assertRaisesRegex(ValueError, "payload checksum"):
            m.verify(self.out, self.revision)

    def test_wrong_plist_even_with_valid_hashes(self):
        info = m.info_plist("0.1.0")
        info["LSMinimumSystemVersion"] = "12.0"
        self.files[m.PLIST] = plistlib.dumps(info)
        self.repack(refresh=True)
        with self.assertRaisesRegex(ValueError, "Info.plist"):
            m.verify(self.out, self.revision)

    def test_code_signature_metadata_not_runtime_approval(self):
        for key, bad in (("notarized", True), ("runtime_verified", True),
                         ("publication_authorized", True), ("signing", "Developer ID")):
            old = self.info[key]
            self.info[key] = bad
            self.repack()
            with self.assertRaisesRegex(ValueError, "build metadata"):
                m.verify(self.out, self.revision)
            self.info[key] = old

    def test_extra_member_and_missing_seal(self):
        self.files["../outside"] = b"bad"
        self.repack()
        with self.assertRaisesRegex(ValueError, "unexpected"):
            m.verify(self.out, self.revision)
        self.files.pop("../outside")
        self.files.pop(m.SEAL)
        self.repack()
        with self.assertRaisesRegex(ValueError, "member set"):
            m.verify(self.out, self.revision)

    def test_symlink_and_duplicate_members(self):
        raw = gzip.decompress(self.bundle.read_bytes())
        for kind in (tarfile.SYMTYPE, tarfile.REGTYPE):
            with tarfile.open(self.bundle, "w:gz") as dst, tarfile.open(fileobj=io.BytesIO(raw)) as src:
                for member in src:
                    dst.addfile(member, src.extractfile(member))
                member = tarfile.TarInfo(f"{self.name}/{m.PLIST}")
                member.type = kind
                if kind == tarfile.SYMTYPE:
                    member.linkname = "/tmp/outside"
                    dst.addfile(member)
                else:
                    member.size = 1
                    dst.addfile(member, io.BytesIO(b"x"))
            self.sums()
            with self.assertRaisesRegex(ValueError, "unexpected"):
                m.verify(self.out, self.revision)

    def test_macho_metadata_independently_rechecked(self):
        self.info["macho"][m.BINARIES[0]]["minimum_os"] = "12.0.0"
        self.repack()
        with self.assertRaisesRegex(ValueError, "Mach-O metadata"):
            m.verify(self.out, self.revision)

    def test_native_build_and_signature_check_reject_linux(self):
        with patch.object(m.platform, "system", return_value="Linux"):
            with self.assertRaisesRegex(ValueError, "native Apple Silicon"):
                m.build("HEAD", self.root/"not-created")
            with self.assertRaisesRegex(ValueError, "native Apple Silicon"):
                m.verify(self.out, self.revision, native_check=True)
        self.assertFalse((self.root/"not-created").exists())


if __name__ == "__main__":
    unittest.main()
