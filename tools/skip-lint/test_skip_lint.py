"""Self-test for tools/skip-lint/skip_lint.py on the fixture trees in fixtures/ (CR-098).

Run: python3 tools/skip-lint/test_skip_lint.py -v
Each fixture is a root laid out as crates/<x>/tests/*.rs; the lint runs as a subprocess from a
temporary working directory, the way ci.yml rust-pg-all runs it.
"""
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
LINT = os.path.join(HERE, "skip_lint.py")
FIXTURES = os.path.join(HERE, "fixtures")


def run(*args):
    with tempfile.TemporaryDirectory() as cwd:
        return subprocess.run([sys.executable, LINT, *args], cwd=cwd, capture_output=True, text=True)


class SkipLint(unittest.TestCase):
    def lint(self, fixture):
        return run(os.path.join(FIXTURES, fixture))

    def test_raw_println_skip_then_return_fails(self):
        r = self.lint("raw_println")
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertEqual(r.stdout.splitlines(), [
            "crates/x/tests/pg.rs:4: skip_means_fail: println! of a SKIP line; use require_pg::skip(...)",
        ])

    def test_raw_eprintln_skip_fails(self):
        r = self.lint("raw_eprintln")
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertEqual(r.stdout.splitlines(), [
            "crates/x/tests/pg/main.rs:5: skip_means_fail: eprintln! of a SKIP line; use require_pg::skip(...)",
        ])

    def test_require_pg_skip_passes(self):
        r = self.lint("helper")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("ok, 1 files", r.stdout)

    def test_skip_in_comment_only_passes(self):
        r = self.lint("comment_only")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_sql_skip_locked_outside_print_passes(self):
        r = self.lint("sql_skip_locked")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_write_macros_with_a_writer_fail(self):
        with tempfile.TemporaryDirectory() as root:
            tests = os.path.join(root, "crates", "y", "tests")
            os.makedirs(tests)
            with open(os.path.join(tests, "w.rs"), "w") as f:
                f.write('fn f(o: &mut String) {\n    writeln!(o, "  SKIP pg: x").unwrap();\n'
                        '    write!(std::io::stderr().lock(), r"SKIP db").unwrap();\n}\n')
            r = run(root)
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertEqual([l.split(": skip_means_fail")[0] for l in r.stdout.splitlines()],
                         ["crates/y/tests/w.rs:2", "crates/y/tests/w.rs:3"])

    def test_bad_usage_exits_2(self):
        self.assertEqual(run("a", "b").returncode, 2)
        with tempfile.TemporaryDirectory() as empty:
            self.assertEqual(run(empty).returncode, 2)


if __name__ == "__main__":
    unittest.main()
