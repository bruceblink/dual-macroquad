"""Positive and negative checks for release metadata validation."""
import unittest
from check_release import validate, version_core


class ReleaseMetadataTests(unittest.TestCase):
    def setUp(self):
        self.packages = {"dual-client": "0.1.0-preview.1", "dual-sim": "0.1.0-preview.1"}
        self.locked = [
            {"name": name, "version": version}
            for name, version in self.packages.items()
        ]
        self.changelog = "# Changelog\n\n## [Unreleased]\n"

    def test_project_semver_grammar_and_numeric_core(self):
        for version, core in (("0.1.0", "0.1.0"), ("0.1.0-preview.1", "0.1.0"),
                              ("1.2.3-rc.0", "1.2.3"), ("1.2.3-01a.0", "1.2.3")):
            with self.subTest(version=version):
                self.assertEqual(version_core(version), core)
                packages = {"a": version, "b": version}
                locked = [{"name": n, "version": v} for n, v in packages.items()]
                self.assertEqual(validate(packages, locked, self.changelog), version)
        for bad in ("01.2.3", "1.2.3-01", "1.2.3-preview.01", "1.2.3+build",
                    "1.2.3-", "1.2.3-rc..1", "1.2.3-rc/1", "1.2.٣"):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                version_core(bad)

    def test_development_version(self):
        self.assertEqual(validate(self.packages, self.locked, self.changelog), "0.1.0-preview.1")

    def test_prepared_version(self):
        self.assertEqual(validate(
            self.packages, self.locked,
            self.changelog + "\n## [0.1.0-preview.1] - 2026-12-13\n", "0.1.0-preview.1"
        ), "0.1.0-preview.1")

    def test_mixed_versions_rejected(self):
        self.packages["dual-sim"] = "0.2.0"
        with self.assertRaises(ValueError):
            validate(self.packages, self.locked, self.changelog)

    def test_lock_mismatch_rejected(self):
        self.locked[0]["version"] = "0.2.0"
        with self.assertRaises(ValueError):
            validate(self.packages, self.locked, self.changelog)

    def test_unprepared_release_rejected(self):
        with self.assertRaises(ValueError):
            validate(self.packages, self.locked, self.changelog, "0.1.0-preview.1")

    def test_wrong_requested_version_rejected(self):
        with self.assertRaises(ValueError):
            validate(self.packages, self.locked, self.changelog, "0.2.0")

    def test_invalid_or_duplicate_release_entry_rejected(self):
        for entries in (
            "## [0.1.0-preview.1] - 2026-02-30\n",
            "## [0.1.0-preview.1] - 2026-12-13\n## [0.1.0-preview.1] - 2026-12-13\n",
        ):
            with self.subTest(entries=entries), self.assertRaises(ValueError):
                validate(self.packages, self.locked, self.changelog + entries, "0.1.0-preview.1")

    def test_missing_or_duplicate_unreleased_rejected(self):
        for changelog in ("# Changelog\n", self.changelog * 2):
            with self.subTest(changelog=changelog), self.assertRaises(ValueError):
                validate(self.packages, self.locked, changelog)


if __name__ == "__main__":
    unittest.main()
