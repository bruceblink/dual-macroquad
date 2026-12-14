"""Offline regression tests for the native package contract (no Cargo build)."""
import gzip
import io
import struct
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path

import package_native as p


def fake_elf():
    data = bytearray(64)
    data[:7] = b"\x7fELF\x02\x01\x01"
    struct.pack_into("<HH", data, 16, 3, 62)
    return bytes(data)


def workspace_fixture(repo, version):
    # Exact source metadata in every synthetic archive; no Cargo invocation.
    member = repo / "crates/a"
    member.mkdir(parents=True, exist_ok=True)
    (repo / "Cargo.toml").write_bytes(b'[workspace]\nmembers = ["crates/a"]\n')
    (member / "Cargo.toml").write_bytes(
        f'[package]\nname = "fixture"\nversion = "{version}"\n'.encode())
    (repo / "Cargo.lock").write_bytes(
        f'version = 4\n\n[[package]]\nname = "fixture"\nversion = "{version}"\n'.encode())
    (repo / "CHANGELOG.md").write_bytes(b"# Changelog\n\n## [Unreleased]\n")


class NativePackageTests(unittest.TestCase):
    version = "0.1.0"

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.repo = self.root / "repo"
        self.repo.mkdir()
        self.out = self.root / "out"
        self.out.mkdir()
        subprocess.run(["git", "init", "-q", str(self.repo)], check=True)
        workspace_fixture(self.repo, self.version)
        (self.repo / "LICENSE").write_text("test license\n")
        (self.repo / "docs").mkdir()
        (self.repo / "docs/NATIVE_RUN.md").write_text("Run fixture\n")
        nested = self.repo / "crates" / "a"
        nested.mkdir(parents=True, exist_ok=True)
        (nested / "run.sh").write_text("echo fixture\n")
        (nested / "run.sh").chmod(0o755)
        (self.repo / "crates.md").write_text("sort boundary\n")
        subprocess.run(["git", "add", "."], cwd=self.repo, check=True)
        subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                        "-c", "commit.gpgsign=false", "commit", "-qm", "fixture"], cwd=self.repo, check=True)
        self.revision = p.run(["git", "rev-parse", "HEAD"], self.repo).strip()
        self.tree = p.run(["git", "rev-parse", "HEAD^{tree}"], self.repo).strip()
        self.name = f"dual-dev-v{self.version}-{self.revision[:12]}-linux-x86_64-gnu"
        self.bundle = self.out / (self.name + ".tar.gz")
        self.source = self.out / (self.name + "-source.tar.gz")
        p.write_gzip(self.source, p.run(["git", "archive", "--format=tar", "HEAD"],
                                        self.repo, binary=True))
        self.files = {
            **{n: fake_elf() for n in p.BINARIES},
            "LICENSE": (self.repo / "LICENSE").read_bytes(),
            "RUN.md": b"Run fixture\n",
            "DEPENDENCIES.json": b"[]\n",
        }
        self.info = {
            "schema": 1, "kind": "development", "publication_authorized": False,
            "version": self.version, "revision": self.revision, "tree": self.tree,
            "target": p.TARGET,
            "cargo_lock_sha256": p.digest((self.repo / "Cargo.lock").read_bytes()),
            "source_archive": {"name": self.source.name, "sha256": p.digest(self.source.read_bytes())},
            "files": {n: {"sha256": p.digest(b), "bytes": len(b)} for n, b in self.files.items()},
            "abi": {n: {"needed": [], "glibc_symbols": []} for n in p.BINARIES},
            "license_audit": "pending",
        }
        self.repack()

    def sums(self):
        (self.out / "SHA256SUMS").write_text("".join(
            f"{p.digest(f.read_bytes())}  {f.name}\n" for f in (self.bundle, self.source)
        ), encoding="ascii")

    def repack(self):
        p.archive_payload(self.bundle, self.name,
                          {**self.files, "BUILD.json": p.json_bytes(self.info)})
        self.sums()

    def test_prerelease_archive_and_renamed_version(self):
        self.version = "0.1.0-preview.1"
        self.setUp()
        self.assertEqual(p.verify(self.out)["version"], self.version)
        # Rename both archives and regenerate metadata + hashes; source
        # manifests still say preview.1, so the verifier must reject.
        old_bundle, old_source = self.bundle, self.source
        self.name = self.name.replace("preview.1", "preview.2")
        self.bundle = self.out / (self.name + ".tar.gz")
        self.source = self.out / (self.name + "-source.tar.gz")
        old_source.rename(self.source)
        old_bundle.unlink()
        self.info["version"] = "0.1.0-preview.2"
        self.info["source_archive"]["name"] = self.source.name
        self.repack()
        with self.assertRaisesRegex(ValueError, "source workspace version mismatch"):
            p.verify(self.out)

    def test_valid_bundle_and_normalized_archive(self):
        before = self.bundle.read_bytes()
        self.repack()
        self.assertEqual(self.bundle.read_bytes(), before)
        self.assertEqual(p.verify(self.out), self.info)

    def test_outer_checksum_rejects_corruption(self):
        self.bundle.write_bytes(self.bundle.read_bytes() + b"bad")
        with self.assertRaisesRegex(ValueError, "archive checksum"):
            p.verify(self.out)

    def test_duplicate_checksum_and_path_traversal_rejected(self):
        good = (self.out / "SHA256SUMS").read_text()
        for extra in (good.splitlines()[0], "0" * 64 + "  ../escape.tar.gz"):
            (self.out / "SHA256SUMS").write_text(good + extra + "\n")
            with self.assertRaises(ValueError):
                p.verify(self.out)

    def test_inner_checksum_rejects_tampered_payload(self):
        self.files["RUN.md"] = b"altered\n"
        self.repack()
        with self.assertRaisesRegex(ValueError, "payload checksum"):
            p.verify(self.out)

    def test_publication_flag_and_target_rejected(self):
        for field, bad in (("publication_authorized", True), ("target", "aarch64-apple-darwin")):
            old = self.info[field]
            self.info[field] = bad
            self.repack()
            with self.assertRaisesRegex(ValueError, "metadata"):
                p.verify(self.out)
            self.info[field] = old

    def test_source_revision_and_lock_rejected(self):
        old = self.info["revision"]
        # Keep the filename's short revision prefix but alter the full commit.
        self.info["revision"] = old[:12] + ("0" if old[12] != "0" else "1") + old[13:]
        self.repack()
        with self.assertRaisesRegex(ValueError, "source archive commit"):
            p.verify(self.out)
        self.info["revision"] = old
        self.info["cargo_lock_sha256"] = "0" * 64
        self.repack()
        with self.assertRaisesRegex(ValueError, "source content"):
            p.verify(self.out)

    def test_elf_rejects_other_architecture_even_with_matching_hashes(self):
        data = bytearray(fake_elf())
        struct.pack_into("<H", data, 18, 183)
        self.files[p.BINARIES[0]] = bytes(data)
        self.info["files"][p.BINARIES[0]] = {"sha256": p.digest(data), "bytes": len(data)}
        self.repack()
        with self.assertRaisesRegex(ValueError, "x86_64 executable"):
            p.verify(self.out)

    def test_unexpected_member_and_missing_file_rejected(self):
        self.files["../escape"] = b"bad"
        self.repack()
        with self.assertRaisesRegex(ValueError, "unexpected"):
            p.verify(self.out)
        self.files.pop("../escape")
        self.files.pop("RUN.md")
        self.repack()
        with self.assertRaisesRegex(ValueError, "member set"):
            p.verify(self.out)

    def test_symlink_and_duplicate_member_rejected(self):
        original = self.bundle.read_bytes()
        for duplicate in (False, True):
            content = gzip.decompress(original)
            src = tarfile.open(fileobj=io.BytesIO(content), mode="r:")
            with tarfile.open(self.bundle, "w:gz") as dst:
                for member in src:
                    dst.addfile(member, src.extractfile(member))
                member = tarfile.TarInfo(f"{self.name}/LICENSE")
                if duplicate:
                    member.size = 1
                    dst.addfile(member, io.BytesIO(b"x"))
                else:
                    member.type = tarfile.SYMTYPE
                    member.linkname = "/tmp/bad"
                    dst.addfile(member)
            src.close()
            self.sums()
            with self.assertRaisesRegex(ValueError, "unexpected"):
                p.verify(self.out)

    def test_source_tree_mismatch_rejected(self):
        self.info["tree"] = "0" * 40
        self.repack()
        with self.assertRaisesRegex(ValueError, "source archive tree"):
            p.verify(self.out)

    def test_source_member_traversal_or_link_rejected(self):
        for kind in (tarfile.REGTYPE, tarfile.SYMTYPE):
            data = io.BytesIO()
            with tarfile.open(fileobj=data, mode="w") as archive:
                entry = tarfile.TarInfo("../escape" if kind == tarfile.REGTYPE else "link")
                entry.type = kind
                if kind == tarfile.SYMTYPE:
                    entry.linkname = "/tmp/escape"
                archive.addfile(entry)
            data.seek(0)
            with tarfile.open(fileobj=data) as archive, self.assertRaises(ValueError):
                p.source_tree(archive)

    def test_existing_destination_refused_before_build(self):
        with self.assertRaisesRegex(ValueError, "already exist"):
            p.build("HEAD", self.out)


if __name__ == "__main__":
    unittest.main()
