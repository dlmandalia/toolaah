"""Unit tests for tools/cov-hot on synthetic lcov and TOML fixtures (CR-097).

Run: python3 tools/test_cov_hot.py -v
The `cargo metadata` lookup is stubbed, so no workspace build is needed.
"""
import contextlib
import importlib.machinery
import importlib.util
import io
import os
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
_loader = importlib.machinery.SourceFileLoader("cov_hot", os.path.join(HERE, "cov-hot"))
_spec = importlib.util.spec_from_loader("cov_hot", _loader)
cov_hot = importlib.util.module_from_spec(_spec)
_loader.exec_module(cov_hot)

CONFIG = """
[[hot_path]]
name = "alpha path"
crates = ["crate-a"]
contracts = "x"

[[hot_path]]
name = "beta path"
crates = ["crate-b", "crate-c"]
contracts = "y"
"""


class CovHot(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = self.tmp.name
        self.dirs = {
            name: os.path.join(self.root, sub, name, "src") + os.sep
            for name, sub in (("crate-a", "crates"), ("crate-b", "crates"), ("crate-c", "contracts"))
        }
        self.config = self.write("hot-paths.toml", CONFIG)
        self._orig = cov_hot.crate_dirs
        cov_hot.crate_dirs = lambda: dict(self.dirs)

    def tearDown(self):
        cov_hot.crate_dirs = self._orig
        self.tmp.cleanup()

    def write(self, name, text):
        path = os.path.join(self.root, name)
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
        return path

    def lcov(self, records):
        lines = []
        for crate, lf, lh in records:
            lines += [f"SF:{self.dirs[crate]}lib.rs", f"LF:{lf}", f"LH:{lh}", "end_of_record"]
        return self.write("lcov.info", "\n".join(lines) + "\n")

    def run_main(self, *argv):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            try:
                code = cov_hot.main(list(argv))
            except SystemExit as e:
                code = e.code
        return code, out.getvalue(), err.getvalue()

    def test_all_at_100_exits_0(self):
        lcov = self.lcov([("crate-a", 10, 10), ("crate-b", 5, 5), ("crate-c", 7, 7)])
        code, out, _ = self.run_main("--lcov", lcov, "--min", "100", "--config", self.config)
        self.assertEqual(code, 0)
        self.assertEqual(len(out.splitlines()), 3)
        self.assertNotIn("BELOW", out)

    def test_one_crate_below_exits_1_and_is_named(self):
        lcov = self.lcov([("crate-a", 10, 10), ("crate-b", 4, 3), ("crate-c", 7, 7)])
        code, out, _ = self.run_main("--lcov", lcov, "--min", "100", "--config", self.config)
        self.assertEqual(code, 1)
        below = [l for l in out.splitlines() if "BELOW" in l]
        self.assertEqual(below, ["beta path\tcrate-b\t75.00\tBELOW"])

    def test_crate_without_records_exits_1_at_0_percent(self):
        lcov = self.lcov([("crate-a", 10, 10), ("crate-b", 5, 5)])
        code, out, _ = self.run_main("--lcov", lcov, "--min", "100", "--config", self.config)
        self.assertEqual(code, 1)
        self.assertIn("beta path\tcrate-c\t0.00\tBELOW", out)

    def test_unknown_crate_exits_1(self):
        del self.dirs["crate-a"]
        lcov = self.lcov([("crate-b", 5, 5), ("crate-c", 7, 7)])
        code, out, _ = self.run_main("--lcov", lcov, "--min", "100", "--config", self.config)
        self.assertEqual(code, 1)
        self.assertIn("alpha path\tcrate-a\t0.00\tBELOW (not in workspace)", out)

    def test_missing_lcov_exits_2(self):
        missing = os.path.join(self.root, "nope.info")
        code, _, err = self.run_main("--lcov", missing, "--min", "100", "--config", self.config)
        self.assertEqual(code, 2)
        self.assertIn("cannot read lcov", err)


if __name__ == "__main__":
    unittest.main()
