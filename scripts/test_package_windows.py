"""Portable PE/ZIP regression tests, with synthetic non-runnable images."""
import io
import stat
import struct
import subprocess
import tempfile
import unittest
import warnings
import zipfile
from pathlib import Path
from unittest.mock import patch

import package_native as n
from test_native_package import workspace_fixture
import package_windows as w


def fixture(machine=0x8664, subsystem=3, direct=("KERNEL32.dll",),
            delayed=("USER32.dll",), certificate=False):
    # One executable section. Data directories point to bounded raw bytes.
    # Deliberately not a real program; exercise the parser, not the loader.
    data = bytearray(0x800)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 0x3c, 0x80)
    data[0x80:0x84] = b"PE\0\0"
    struct.pack_into("<HHIIIHH", data, 0x84, machine, 1, 0, 0, 0, 240, 0x22)
    opt = 0x98
    struct.pack_into("<H", data, opt, 0x20b)
    struct.pack_into("<I", data, opt+16, 0x1000)
    struct.pack_into("<Q", data, opt+24, 0x140000000)
    struct.pack_into("<HH", data, opt+40, 6, 0)
    struct.pack_into("<HH", data, opt+48, 6, 0)
    struct.pack_into("<II", data, opt+56, 0x2000, 0x200)
    struct.pack_into("<HH", data, opt+68, subsystem, 0x8160)
    struct.pack_into("<I", data, opt+108, 16)
    sec = opt+240
    data[sec:sec+8] = b".text\0\0\0"
    struct.pack_into("<4I", data, sec+8, 0x600, 0x1000, 0x600, 0x200)
    struct.pack_into("<I", data, sec+36, 0x60000020)
    data[0x200] = 0xc3
    names = 0x500

    def put_name(name):
        nonlocal names
        b = name.encode("ascii") + b"\0"
        at = names
        data[at:at+len(b)] = b
        names += len(b)
        return at - 0x200 + 0x1000

    if direct:
        struct.pack_into("<II", data, opt+112+8, 0x1100, 20*(len(direct)+1))
        for i, name in enumerate(direct):
            struct.pack_into("<5I", data, 0x300+20*i, 0x1200, 0, 0, put_name(name), 0x1200)
    if delayed:
        struct.pack_into("<II", data, opt+112+13*8, 0x1180, 32*(len(delayed)+1))
        for i, name in enumerate(delayed):
            struct.pack_into("<8I", data, 0x380+32*i, 1, put_name(name), 0, 0, 0, 0, 0, 0)
    if certificate:
        struct.pack_into("<II", data, opt+112+4*8, 0x700, 16)
    return bytes(data)


class PETests(unittest.TestCase):
    def test_direct_and_delayed_system_imports(self):
        info = w.pe(fixture(direct=("KERNEL32.dll", "api-ms-win-core-synch-l1-2-0.dll"),
                            delayed=("USER32.dll",)))
        self.assertEqual(info["architecture"], "x86_64")
        self.assertEqual(info["format"], "PE32+")
        self.assertEqual(info["imports"], ["api-ms-win-core-synch-l1-2-0.dll", "kernel32.dll"])
        self.assertEqual(info["delay_imports"], ["user32.dll"])
        self.assertFalse(info["authenticode_present"])

    def test_no_imports_and_gui_client(self):
        self.assertEqual(w.pe(fixture(subsystem=2, direct=(), delayed=()))["imports"], [])
        with self.assertRaisesRegex(ValueError, "console subsystem"):
            w.binary_facts({p: fixture(subsystem=2) for p in w.BINARIES})

    def test_wrong_architecture_dll_and_pe32_rejected(self):
        for b in [fixture(machine=0x14c), fixture(machine=0xaa64)]:
            with self.assertRaises(ValueError):
                w.pe(b)
        for offset, fmt, value in ((0x96, "<H", 0x2022), (0x98, "<H", 0x10b)):
            data = bytearray(fixture())
            struct.pack_into(fmt, data, offset, value)
            with self.assertRaises(ValueError):
                w.pe(data)

    def test_unknown_and_path_imports_rejected(self):
        for name in ("vcruntime140.dll", "foreign.dll", "../kernel32.dll",
                     r"C:\Windows\kernel32.dll", "@rpath.dll"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                w.pe(fixture(direct=(name,)))
        with self.assertRaisesRegex(ValueError, "unreviewed"):
            w.pe(fixture(delayed=("external.dll",)))

    def test_invalid_rva_directory_and_termination(self):
        for offset, value in ((0x98+112+8, 0x900000), (0x98+112+12, 20),
                              (0x30c, 0x1600), (0x380, 0), (0x98+108, 17)):
            data = bytearray(fixture())
            struct.pack_into("<I", data, offset, value)
            with self.subTest(offset=offset), self.assertRaises(ValueError):
                w.pe(data)

    def test_certificate_rejected(self):
        with self.assertRaisesRegex(ValueError, "certificate table"):
            w.pe(fixture(certificate=True))

    def test_truncated_headers_and_non_executable_entry_rejected(self):
        for b in (b"not PE", fixture()[:65], fixture()[:0x190], fixture()[:-1]):
            with self.assertRaises(ValueError):
                w.pe(b)
        data = bytearray(fixture())
        struct.pack_into("<I", data, 0x98+240+36, 0x40000040)
        with self.assertRaisesRegex(ValueError, "not executable"):
            w.pe(data)

    def test_overlapping_section_ranges(self):
        data = bytearray(fixture())
        struct.pack_into("<H", data, 0x86, 2)
        sec = 0x98+240
        data[sec+40:sec+80] = data[sec:sec+40]
        with self.assertRaisesRegex(ValueError, "overlapping"):
            w.pe(data)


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
        (self.repo/"docs").mkdir()
        (self.repo/"docs/WINDOWS_RUN.md").write_bytes(b"fixture run\n")
        (self.repo/"LICENSE").write_bytes(b"fixture license\n")
        workspace_fixture(self.repo, self.version)
        subprocess.run(["git","add","."],cwd=self.repo,check=True)
        subprocess.run(["git","-c","user.name=Fixture","-c","user.email=fixture@example.invalid",
                        "-c","commit.gpgsign=false","commit","-qm","fixture"],cwd=self.repo,check=True)
        self.rev=n.run(["git","rev-parse","HEAD"],self.repo).strip()
        self.tree=n.run(["git","rev-parse","HEAD^{tree}"],self.repo).strip()
        self.name=f"dual-dev-v{self.version}-{self.rev[:12]}-windows-x64-msvc"
        self.bundle=self.out/(self.name+".zip")
        self.source=self.out/(self.name+"-source.tar.gz")
        n.write_gzip(self.source,n.run(["git","archive","--format=tar","HEAD"],self.repo,binary=True))
        self.files={**{p:fixture() for p in w.BINARIES},
                    "LICENSE":(self.repo/"LICENSE").read_bytes(),
                    "RUN.md":(self.repo/"docs/WINDOWS_RUN.md").read_bytes(),
                    "DEPENDENCIES.json":b"[]\n"}
        self.info={"schema":1,"kind":"development","target":w.TARGET,"version":self.version,
                   "revision":self.rev,"tree":self.tree,
                   "cargo_lock_sha256":n.digest((self.repo/"Cargo.lock").read_bytes()),
                   "source_archive":{"name":self.source.name,"sha256":n.digest(self.source.read_bytes())},
                   "pe":w.binary_facts(self.files),"signing":"unsigned-development","crt_policy":"static-msvc",
                   "runtime_verified":False,"publication_authorized":False,"license_audit":"pending"}
        self.repack(True)

    def sums(self):
        (self.out/"SHA256SUMS").write_text("".join(
            f"{n.digest(p.read_bytes())}  {p.name}\n" for p in (self.bundle,self.source)),encoding="ascii")

    def repack(self, refresh=False):
        if refresh:
            self.info["files"]={p:{"sha256":n.digest(b),"bytes":len(b)} for p,b in self.files.items()}
        w.write_bundle(self.bundle,self.name,{**self.files,"BUILD.json":n.json_bytes(self.info)})
        self.sums()

    def test_prerelease_archive_and_renamed_version(self):
        self.version = "0.1.0-preview.1"
        self.setUp()
        self.assertEqual(w.verify(self.out, self.rev)["version"], self.version)
        old_bundle, old_source = self.bundle, self.source
        self.name = self.name.replace("preview.1", "preview.2")
        self.bundle = self.out / (self.name + ".zip")
        self.source = self.out / (self.name + "-source.tar.gz")
        old_source.rename(self.source)
        old_bundle.unlink()
        self.info["version"] = "0.1.0-preview.2"
        self.info["source_archive"]["name"] = self.source.name
        self.repack(True)
        with self.assertRaisesRegex(ValueError, "source workspace version mismatch"):
            w.verify(self.out, self.rev)

    def test_normalized_valid_bundle(self):
        old=self.bundle.read_bytes()
        self.repack()
        self.assertEqual(old,self.bundle.read_bytes())
        self.assertEqual(w.verify(self.out,self.rev),self.info)

    def test_wrong_revision_tree_or_source(self):
        with self.assertRaises(ValueError):
            w.verify(self.out,"0"*40)
        self.info["tree"]="0"*40
        self.repack()
        with self.assertRaisesRegex(ValueError,"source commit/tree"):
            w.verify(self.out,self.rev)
        self.info["tree"]=self.tree
        self.files["RUN.md"]=b"changed"
        self.repack(True)
        with self.assertRaisesRegex(ValueError,"source payload"):
            w.verify(self.out,self.rev)

    def test_outer_and_inner_corruption(self):
        self.bundle.write_bytes(self.bundle.read_bytes()+b"extra")
        with self.assertRaisesRegex(ValueError,"archive checksum"):
            w.verify(self.out,self.rev)
        self.files["LICENSE"]=b"bad"
        self.repack()
        with self.assertRaisesRegex(ValueError,"payload checksum"):
            w.verify(self.out,self.rev)

    def test_pe_metadata_and_status_not_trusted(self):
        for key,bad in (("publication_authorized",True),("runtime_verified",True),
                        ("signing","signed"),("crt_policy","dynamic-msvc")):
            old=self.info[key]
            self.info[key]=bad
            self.repack()
            with self.assertRaisesRegex(ValueError,"metadata"):
                w.verify(self.out,self.rev)
            self.info[key]=old
        self.info["pe"][w.BINARIES[0]]["imports"]=[]
        self.repack()
        with self.assertRaisesRegex(ValueError,"PE metadata"):
            w.verify(self.out,self.rev)

    def test_extra_traversal_case_and_missing_members(self):
        for name in ("../outside", "bin/DUAL-CLIENT.EXE", r"bin\evil.exe"):
            self.files[name]=b"bad"
            self.repack()
            with self.assertRaisesRegex(ValueError,"unexpected ZIP member"):
                w.verify(self.out,self.rev)
            self.files.pop(name)
        self.files.pop("RUN.md")
        self.repack()
        with self.assertRaisesRegex(ValueError,"member set"):
            w.verify(self.out,self.rev)

    def test_duplicate_and_symlink_rejected(self):
        original=self.bundle.read_bytes()
        for kind in (stat.S_IFREG,stat.S_IFLNK):
            self.bundle.write_bytes(original)
            with zipfile.ZipFile(self.bundle,"a") as archive, warnings.catch_warnings():
                warnings.simplefilter("ignore",UserWarning)
                member=zipfile.ZipInfo(self.name+"/LICENSE")
                member.create_system=3
                member.external_attr=(kind|0o644)<<16
                archive.writestr(member,b"bad")
            self.sums()
            with self.assertRaisesRegex(ValueError,"ZIP member"):
                w.verify(self.out,self.rev)

    def test_native_host_guard(self):
        with patch.object(w.platform,"system",return_value="Linux"):
            with self.assertRaisesRegex(ValueError,"native Windows x64"):
                w.build("HEAD",self.root/"not-created")
        self.assertFalse((self.root/"not-created").exists())


if __name__=="__main__":
    unittest.main()
