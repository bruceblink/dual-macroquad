"""Baseline evidence and path mapping tests; no sudo or network required."""
import unittest
from pathlib import Path
from linux_baseline import mapped_args, validate_facts, RUST_RELEASE, RUST_COMMIT


class BaselineTests(unittest.TestCase):
    def setUp(self):
        self.os = 'ID=ubuntu\nVERSION_ID="22.04"\n'
        self.rustc = f"release: {RUST_RELEASE}\ncommit-hash: {RUST_COMMIT}\nhost: x86_64-unknown-linux-gnu\n"
        self.packages = ("libc6:amd64\t2.35-0ubuntu3.19\nlibc6-dev:amd64\t2.35-0ubuntu3.19\n"
                         "gcc\t11.2\nbinutils\t2.38\nlibasound2-dev:amd64\t1.2\npkg-config\t0.29\n")

    def test_expected_facts(self):
        self.assertEqual(validate_facts(self.os, "glibc 2.35", self.rustc, self.packages)["gcc"], "11.2")

    def test_wrong_os_glibc_or_toolchain_rejected(self):
        for args in [
            (self.os.replace("22.04", "26.04"), "glibc 2.35", self.rustc, self.packages),
            (self.os, "glibc 2.43", self.rustc, self.packages),
            (self.os, "glibc 2.35", self.rustc.replace(RUST_COMMIT, "bad"), self.packages),
            (self.os, "glibc 2.35", self.rustc, self.packages.replace("2.35-", "2.43-")),
        ]:
            with self.subTest(args=args), self.assertRaises(ValueError):
                validate_facts(*args)

    def test_missing_native_dependency_rejected(self):
        with self.assertRaises(ValueError):
            validate_facts(self.os, "glibc 2.35", self.rustc, self.packages.replace("pkg-config\t0.29\n", ""))

    def test_path_mapping(self):
        self.assertEqual(mapped_args(["cargo", "--target-dir", "/tmp/private/target"], Path("/tmp/private")),
                         ["cargo", "--target-dir", "/work/target"])
        with self.assertRaises(ValueError):
            mapped_args(["/tmp/private-other/target"], Path("/tmp/private"))


if __name__ == "__main__":
    unittest.main()
