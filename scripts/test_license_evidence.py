"""Offline source evidence tests, using local fixtures only."""
import io
import json
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path

import license_evidence as e
import package_native as n


def make_crate(name, entries):
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as archive:
        for relative, data in entries.items():
            member = tarfile.TarInfo(f"{name}/{relative}")
            member.size = len(data)
            archive.addfile(member, io.BytesIO(data))
    return buf.getvalue()


class SourceTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.repo = self.root / "repo"
        self.repo.mkdir()
        subprocess.run(["git", "init", "-q", str(self.repo)], check=True)
        (self.repo / "src").mkdir()
        (self.repo / "src/lib.rs").write_text("pub fn demo() {}\n")
        (self.repo / "Cargo.toml").write_text('[package]\nname="demo"\n')
        (self.repo / "LICENSE-MIT").write_text("fixture notice\n")
        subprocess.run(["git", "add", "."], cwd=self.repo, check=True)
        subprocess.run(["git", "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                        "-c", "commit.gpgsign=false", "commit", "-qm", "fixture"],
                       cwd=self.repo, check=True)
        self.revision = n.run(["git", "rev-parse", "HEAD"], self.repo).strip()
        self.tree = n.run(["git", "rev-parse", "HEAD^{tree}"], self.repo).strip()
        self.files = {"Cargo.toml": b"normalized",
                      "Cargo.toml.orig": (self.repo/"Cargo.toml").read_bytes(),
                      "src/lib.rs": (self.repo/"src/lib.rs").read_bytes(),
                      "Cargo.lock": b"generated lock",
                      ".cargo_vcs_info.json": n.json_bytes({"git": {"sha1": self.revision},
                                                         "path_in_vcs": ""})}
        self.upstream = {"Cargo.toml": self.files["Cargo.toml.orig"],
                         "src/lib.rs": self.files["src/lib.rs"],
                         "LICENSE-MIT": b"fixture notice\n"}
        self.output = self.root / "out"
        self.output.mkdir()

    def target(self, raw=None):
        return {"repository": "fixture", "commit": self.revision, "tree": self.tree,
                "crate_sha256": n.digest(raw or b""), "subdir": ""}

    def test_original_bytes_and_generated_exceptions(self):
        match, generated = e.compare_sources(self.files, self.upstream, self.target())
        self.assertEqual(match, ["Cargo.toml.orig", "src/lib.rs"])
        self.assertEqual(generated, [".cargo_vcs_info.json", "Cargo.lock", "Cargo.toml"])

    def test_mismatch_in_source_or_original_manifest_fails(self):
        for path in ("src/lib.rs", "Cargo.toml.orig"):
            files = {**self.files, path: b"changed"}
            with self.subTest(path=path), self.assertRaisesRegex(ValueError, "source mismatch"):
                e.compare_sources(files, self.upstream, self.target())

    def test_vcs_mismatch_dirty_and_path_rejected(self):
        for vcs in ({"git":{"sha1":"0"*40}}, {"git":{"sha1":self.revision,"dirty":True}},
                    {"git":{"sha1":self.revision},"path_in_vcs":"wrong"}):
            with self.subTest(vcs=vcs), self.assertRaises(ValueError):
                e.compare_sources({**self.files,".cargo_vcs_info.json":n.json_bytes(vcs)},
                                  self.upstream,self.target())

    def test_full_upstream_archive_and_notice_recovered(self):
        raw = make_crate("demo-1.0.0", self.files)
        target = self.target(raw)
        package = {"name":"demo","version":"1.0.0","crate":{"sha256":n.digest(raw)}}
        result = e.upstream_evidence(package,raw,target,self.repo,self.output)
        self.assertEqual(result["notice_material_status"],"upstream_candidates_recovered")
        self.assertEqual(result["review"],"pending")
        self.assertEqual(result["tree"],self.tree)
        self.assertEqual(len(result["notices"]),1)
        for row in [result["upstream_archive"],*result["notices"]]:
            self.assertEqual(n.digest((self.output/row["path"]).read_bytes()),row["sha256"])

    def test_changed_lock_or_tree_rejected(self):
        raw=make_crate("demo-1.0.0",self.files)
        package={"name":"demo","version":"1.0.0","crate":{"sha256":n.digest(raw)}}
        for change in ({"crate_sha256":"0"*64},{"tree":"0"*40}):
            with self.subTest(change=change),self.assertRaises(ValueError):
                e.upstream_evidence(package,raw,{**self.target(raw),**change},self.repo,self.output)

    def test_traversal_and_duplicate_rejected(self):
        with self.assertRaises(ValueError):
            e.regular_files(make_crate("demo",{"../bad":b"bad"}),"demo")
        buf=io.BytesIO()
        with tarfile.open(fileobj=buf,mode="w") as t:
            for _ in range(2):
                info=tarfile.TarInfo("demo/a")
                info.size=1
                t.addfile(info,io.BytesIO(b"x"))
        with self.assertRaises(ValueError):
            e.regular_files(buf.getvalue(),"demo")


class ManifestTests(unittest.TestCase):
    def setUp(self):
        self.temp=tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root=Path(self.temp.name)
        (self.root/"source").write_bytes(b"source")
        self.revision="a"*40
        self.sha="b"*64
        self.report={"schema":1,"revision":self.revision,"binary_archive_sha256":self.sha,
                     "publication_authorized":False,"license_review":"pending",
                     "corresponding_source_review":"pending","system_library_and_asset_review":"pending",
                     "files":e.file_manifest(self.root)}
        self.write()

    def write(self):
        (self.root/"EVIDENCE.json").write_bytes(n.json_bytes(self.report))

    def test_valid_set_and_expected_binary_identity(self):
        self.assertEqual(e.verify(self.root,self.revision,self.sha),self.report)
        with self.assertRaisesRegex(ValueError,"identity"):
            e.verify(self.root,self.revision,"c"*64)

    def test_tampered_missing_and_extra_files_rejected(self):
        p=self.root/"source"
        p.write_bytes(b"tampered")
        with self.assertRaisesRegex(ValueError,"checksum"):
            e.verify(self.root,self.revision,self.sha)
        p.unlink()
        with self.assertRaisesRegex(ValueError,"checksum"):
            e.verify(self.root,self.revision,self.sha)
        p.write_bytes(b"source")
        (self.root/"extra").touch()
        with self.assertRaisesRegex(ValueError,"checksum"):
            e.verify(self.root,self.revision,self.sha)

    def test_publication_or_review_cannot_be_authorized_here(self):
        for key,bad in (("publication_authorized",True),("license_review","complete")):
            old=self.report[key]
            self.report[key]=bad
            self.write()
            with self.assertRaisesRegex(ValueError,"status"):
                e.verify(self.root,self.revision,self.sha)
            self.report[key]=old

    def test_symlink_rejected(self):
        (self.root/"link").symlink_to(self.root/"source")
        with self.assertRaisesRegex(ValueError,"file type"):
            e.verify(self.root,self.revision,self.sha)


if __name__ == "__main__":
    unittest.main()
