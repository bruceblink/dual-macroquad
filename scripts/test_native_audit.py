"""Synthetic ABI and registry evidence regression tests, no Cargo or network."""
import io
import tarfile
import tempfile
import unittest
from pathlib import Path

import audit_native as a
import package_native as p


def crate(entries):
    stream = io.BytesIO()
    with tarfile.open(fileobj=stream, mode="w:gz") as archive:
        for name, data in entries:
            member = tarfile.TarInfo(name)
            if data is None:
                member.type = tarfile.SYMTYPE
                member.linkname = "/tmp/outside"
                archive.addfile(member)
            else:
                member.size = len(data)
                archive.addfile(member, io.BytesIO(data))
    return stream.getvalue()


class AbiTests(unittest.TestCase):
    def test_numeric_versions_are_not_lexicographic(self):
        abi = {"bin/a": {"glibc_symbols": ["GLIBC_2.9", "GLIBC_2.34", "GLIBC_2.35"]}}
        self.assertEqual(a.abi_findings(abi, "2.35"), [])
        self.assertEqual(a.abi_findings(abi, "2.9"),
                         [{"binary": "bin/a", "symbol": x, "reason": "exceeds_ceiling"}
                          for x in ("GLIBC_2.34", "GLIBC_2.35")])

    def test_newer_private_and_invalid_symbol_versions_fail(self):
        abi = {"bin/a": {"glibc_symbols": ["GLIBC_2.43", "GLIBC_PRIVATE", "GLIBC_ABI_DT_RELR"]}}
        self.assertEqual([x["reason"] for x in a.abi_findings(abi, "2.35")],
                         ["exceeds_ceiling", "non_numeric_or_private", "non_numeric_or_private"])

    def test_invalid_ceiling_rejected(self):
        for value in ("2", "02.35", "2.035", "2.35-private", "2.35.0.1"):
            with self.subTest(value=value), self.assertRaises(ValueError):
                a.abi_findings({}, value)

    def test_patch_version_boundary(self):
        abi = {"bin/a": {"glibc_symbols": ["GLIBC_2.2.5"]}}
        self.assertEqual(a.abi_findings(abi, "2.2.5"), [])
        self.assertEqual(len(a.abi_findings(abi, "2.2")), 1)


class RegistryTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.output = Path(temp.name)
        self.package = {"name": "demo", "version": "1.2.3", "source": a.REGISTRY,
                        "license": "MIT", "license_file": None}

    def extract(self, entries, package=None):
        data = crate(entries)
        return a.registry_evidence(package or self.package, p.digest(data), data, self.output)

    def test_locked_source_and_nested_notices_preserved(self):
        result = self.extract([("demo-1.2.3/LICENSE-MIT", b"mit"),
                               ("demo-1.2.3/assets/OFL-1.1.txt", b"font"),
                               ("demo-1.2.3/src/lib.rs", b"source")])
        self.assertEqual(result["findings"], [])
        self.assertEqual(result["review"], "pending")
        self.assertEqual(len(result["notices"]), 2)
        self.assertTrue((self.output / result["crate"]["path"]).is_file())
        for notice in result["notices"]:
            self.assertEqual(p.digest((self.output / notice["path"]).read_bytes()), notice["sha256"])

    def test_missing_material_is_recorded_not_fabricated(self):
        result = self.extract([("demo-1.2.3/src/lib.rs", b"source")])
        self.assertEqual(result["notices"], [])
        self.assertEqual(result["findings"], ["no_notice_candidates"])

    def test_declared_nonstandard_license_file_collected(self):
        package = {**self.package, "license": None, "license_file": "legal/terms.txt"}
        result = self.extract([("demo-1.2.3/legal/terms.txt", b"terms")], package)
        self.assertEqual(result["findings"], [])
        self.assertEqual(result["notices"][0]["archive_path"], "legal/terms.txt")

    def test_missing_declared_license_reported(self):
        package = {**self.package, "license_file": "../outside"}
        result = self.extract([("demo-1.2.3/LICENSE", b"license")], package)
        self.assertIn("declared_license_file_missing", result["findings"])

    def test_archive_checksum_is_required(self):
        data = crate([("demo-1.2.3/LICENSE", b"license")])
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            a.registry_evidence(self.package, "0"*64, data, self.output)

    def test_invalid_paths_links_and_duplicates_rejected(self):
        for entries in [
            [("demo-1.2.3/../escape", b"bad")],
            [("other/LICENSE", b"bad")],
            [("demo-1.2.3/LICENSE", None)],
            [("demo-1.2.3/LICENSE", b"a"), ("demo-1.2.3/LICENSE", b"b")],
        ]:
            with self.subTest(entries=entries), self.assertRaises(ValueError):
                self.extract(entries)

    def test_non_registry_source_rejected(self):
        with self.assertRaisesRegex(ValueError, "unsupported source"):
            self.extract([("demo-1.2.3/LICENSE", b"license")],
                         {**self.package, "source": "git+https://example.invalid/demo"})


class LocalDependencyTests(unittest.TestCase):
    def test_exact_identity_and_notice_required(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest = root / "vendor/quad-rand/Cargo.toml"
            manifest.parent.mkdir(parents=True)
            package = {"name": "quad-rand", "version": "0.2.3", "source": None,
                       "license": "MIT", "manifest_path": str(manifest)}
            out = root / "evidence"
            with self.assertRaisesRegex(ValueError, "missing local dependency notice"):
                a.local_dependency_evidence(package, root, None, out)
            (manifest.parent / "LICENSE").write_bytes(b"notice")
            result = a.local_dependency_evidence(package, root, None, out)
            self.assertEqual(result["review"], "pending")
            self.assertEqual((out / result["notice"]["path"]).read_bytes(), b"notice")
            for change in ({"version": "0.2.4"}, {"manifest_path": "/unknown"}, {"license": "ISC"}):
                with self.assertRaisesRegex(ValueError, "unsupported local dependency"):
                    a.local_dependency_evidence({**package, **change}, root, None, out)
            with self.assertRaisesRegex(ValueError, "unexpected local dependency"):
                a.local_dependency_evidence(package, root, "a"*64, out)


if __name__ == "__main__":
    unittest.main()
