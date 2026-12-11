#!/usr/bin/env python3
"""CR-096: factory/bin/hidden-gate fails closed and prints only id / FR / PASS / FAIL."""
from __future__ import annotations

import importlib.machinery
import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

GATE_SRC = Path(__file__).resolve().parents[2] / "factory" / "bin" / "hidden-gate"
HOLDOUT_URL = "git@github.com:dlmandalia/toolaah-holdout.git"
MARKER = "SECRET-BODY-MARKER"


def load_gate():
    name = "factory_hidden_gate_cr096"
    loader = importlib.machinery.SourceFileLoader(name, str(GATE_SRC))
    spec = importlib.util.spec_from_loader(name, loader)
    mod = importlib.util.module_from_spec(spec)
    sys.modules[name] = mod
    loader.exec_module(mod)
    return mod


class HiddenGate(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.home = root / "home"
        self.conf_dir = self.home / ".config" / "toolaah"
        self.conf_dir.mkdir(parents=True)
        self.holdout = root / "holdout-src"
        (self.holdout / "manifest").mkdir(parents=True)
        self.worktree = root / "wt"
        (self.worktree / "marker-dir").mkdir(parents=True)
        self.other_wt = root / "other-wt"
        self.other_wt.mkdir()
        self.tmpdir = root / "tmpdir"
        self.tmpdir.mkdir()
        self.env = os.environ.copy()
        self.env["HOME"] = str(self.home)
        self.env["TMPDIR"] = str(self.tmpdir)

    def tearDown(self):
        self.tmp.cleanup()

    def conf(self, **keys):
        text = "# synthetic\n\n" + "".join(f"{k}={v}\n" for k, v in keys.items())
        (self.conf_dir / "hidden-gate.conf").write_text(text)

    def manifest(self, stem, runner=None, tests=None, raw=None, **extra):
        path = self.holdout / "manifest" / f"{stem}.json"
        if raw is not None:
            path.write_text(raw)
            return
        body = {"job": stem, "issue": 0, "tests": tests if tests is not None else {f"{stem}-T1": "FR-1"}}
        if runner is not None:
            body["runner"] = runner
        body.update(extra)
        path.write_text(json.dumps(body))

    def run_gate(self, job_id="job-a", worktree=None):
        res = subprocess.run(
            [sys.executable, str(GATE_SRC), str(worktree or self.worktree), job_id],
            capture_output=True, text=True, env=self.env,
        )
        return res

    def lines(self, res):
        return res.stdout.splitlines()

    def junit_dir(self, res):
        for line in self.lines(res):
            if line.startswith("hidden-gate: junit="):
                return Path(line.split("=", 1)[1])
        self.fail("no junit= line")

    # AC1
    def test_green_local_dir(self):
        self.manifest("job-a", "true", {"A-1": "FR-10", "A-2": "FR-11"})
        self.manifest("job-b", "true", {"B-1": "FR-20"})
        self.conf(local_dir=self.holdout)
        res = self.run_gate()
        self.assertEqual(0, res.returncode, res.stderr)
        out = self.lines(res)
        for line in ("hidden-gate: A-1 / FR-10 / PASS", "hidden-gate: A-2 / FR-11 / PASS",
                     "hidden-gate: B-1 / FR-20 / PASS", "hidden-gate: source=local-dir"):
            self.assertIn(line, out)
        self.assertEqual("hidden-gate: PASS (3 tests)", out[-1])
        self.assertNotIn("N/A", res.stdout)

    # AC2
    def test_red_on_failing_runner(self):
        self.manifest("job-a", "true", {"A-1": "FR-10"})
        self.manifest("job-b", "false", {"B-1": "FR-20", "B-2": "FR-21"})
        self.conf(local_dir=self.holdout)
        res = self.run_gate()
        self.assertEqual(1, res.returncode)
        out = self.lines(res)
        self.assertIn("hidden-gate: A-1 / FR-10 / PASS", out)
        self.assertIn("hidden-gate: B-1 / FR-20 / FAIL", out)
        self.assertIn("hidden-gate: B-2 / FR-21 / FAIL", out)
        self.assertEqual("hidden-gate: FAIL (2 failed of 3)", out[-1])
        xml = (self.junit_dir(res) / "job-b.xml").read_text()
        self.assertIn('message="runner exit 1"', xml)

    # AC3
    def test_red_without_config(self):
        self.manifest("job-a", "true")
        res = self.run_gate()
        self.assertEqual(1, res.returncode)
        self.assertIn("hidden-gate.conf", res.stderr)
        self.assertNotIn("PASS", res.stdout + res.stderr)
        self.assertNotIn("N/A", res.stdout + res.stderr)

    def test_red_with_missing_local_dir(self):
        missing = Path(self.tmp.name) / "no-such-dir"
        self.conf(local_dir=missing)
        res = self.run_gate()
        self.assertEqual(1, res.returncode)
        self.assertIn("local_dir", res.stderr)
        self.assertNotIn("PASS", res.stdout + res.stderr)
        self.assertNotIn("N/A", res.stdout + res.stderr)
        self.assertNotIn(str(missing), res.stdout + res.stderr)

    def test_red_with_empty_config(self):
        self.conf()
        res = self.run_gate()
        self.assertEqual(1, res.returncode)
        self.assertEqual("", res.stdout)

    # AC4
    def test_key_mode_0644_is_red_without_fallback(self):
        self.manifest("job-a", "true")
        key = self.home / "synthetic-key"
        key.write_text("not a key\n")
        key.chmod(0o644)
        self.conf(key_file=key, local_dir=self.holdout)
        res = self.run_gate()
        self.assertEqual(1, res.returncode)
        self.assertIn("key_file", res.stderr)
        self.assertNotIn(str(key), res.stdout + res.stderr)
        self.assertNotIn("PASS", res.stdout)

    def test_missing_key_file_is_red(self):
        self.manifest("job-a", "true")
        key = self.home / "no-such-key"
        self.conf(key_file=key, local_dir=self.holdout)
        res = self.run_gate()
        self.assertEqual(1, res.returncode)
        self.assertIn("key_file", res.stderr)
        self.assertNotIn(str(key), res.stdout + res.stderr)

    def _bare_repo(self):
        """A local bare repo with the holdout fixtures; git's insteadOf maps the holdout URL to it."""
        bare = Path(self.tmp.name) / "holdout.git"
        git = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid"]
        subprocess.run(["git", "init", "-q", "-b", "main", str(self.holdout)], check=True)
        subprocess.run([*git, "-C", str(self.holdout), "add", "-A"], check=True)
        subprocess.run([*git, "-C", str(self.holdout), "commit", "-q", "-m", "fixtures"], check=True)
        subprocess.run(["git", "clone", "-q", "--bare", str(self.holdout), str(bare)], check=True)
        return bare

    def _key(self):
        key = self.home / "synthetic-key"
        key.write_text("not a key\n")
        key.chmod(0o600)
        return key

    def _insteadof(self, target):
        self.env["GIT_CONFIG_COUNT"] = "1"
        self.env["GIT_CONFIG_KEY_0"] = f"url.{target}.insteadOf"
        self.env["GIT_CONFIG_VALUE_0"] = HOLDOUT_URL

    def test_repo_source_clones_and_cleans_scratch(self):
        self.manifest("job-a", "true", {"A-1": "FR-10"})
        bare = self._bare_repo()
        self._insteadof(f"file://{bare}")
        key = self._key()
        self.conf(key_file=key)
        res = self.run_gate()
        self.assertEqual(0, res.returncode, res.stderr)
        self.assertIn("hidden-gate: source=repo", self.lines(res))
        self.assertNotIn(str(key), res.stdout + res.stderr)
        scratch = self.home / ".toolaah-factory" / "hidden-gate"
        self.assertEqual([], list(scratch.iterdir()))

    def test_clone_failure_falls_back_to_local_dir(self):
        self.manifest("job-a", "true", {"A-1": "FR-10"})
        self._insteadof(f"file://{Path(self.tmp.name) / 'no-such-repo.git'}")
        self.conf(key_file=self._key(), local_dir=self.holdout)
        res = self.run_gate()
        self.assertEqual(0, res.returncode, res.stderr)
        self.assertIn("hidden-gate: source=local-dir", self.lines(res))
        self.assertNotIn(str(self.holdout), res.stdout + res.stderr)

    def test_clone_failure_without_local_dir_is_red(self):
        self._insteadof(f"file://{Path(self.tmp.name) / 'no-such-repo.git'}")
        self.conf(key_file=self._key())
        res = self.run_gate()
        self.assertEqual(1, res.returncode)
        self.assertNotIn("PASS", res.stdout)

    # AC5
    def test_runner_output_never_leaks(self):
        self.manifest("job-a", f"echo {MARKER}; echo {MARKER} >&2; exit 1", {"A-1": "FR-10"})
        self.conf(local_dir=self.holdout)
        res = self.run_gate()
        self.assertEqual(1, res.returncode)
        self.assertNotIn(MARKER, res.stdout + res.stderr)
        self.assertNotIn(str(self.holdout), res.stdout + res.stderr)
        junit = self.junit_dir(res)
        files = list(junit.iterdir())
        self.assertTrue(files)
        for f in files:
            text = f.read_text()
            self.assertNotIn(MARKER, text)
            self.assertNotIn(str(self.holdout), text)
            self.assertNotIn(str(self.worktree), text)

    # AC6
    def test_na_when_no_manifest_for_job(self):
        self.manifest("job-b", "true", {"B-1": "FR-20"})
        self.manifest("job-c", "true", {"C-1": "FR-30"})
        self.conf(local_dir=self.holdout)
        res = self.run_gate("job-a")
        self.assertEqual(0, res.returncode, res.stderr)
        self.assertIn("hidden-gate: N/A no holdout tests for job-a", self.lines(res))
        self.assertEqual("hidden-gate: PASS (2 tests)", self.lines(res)[-1])

    def test_na_still_red_when_another_manifest_fails(self):
        self.manifest("job-b", "true", {"B-1": "FR-20"})
        self.manifest("job-c", "false", {"C-1": "FR-30"})
        self.conf(local_dir=self.holdout)
        res = self.run_gate("job-a")
        self.assertEqual(1, res.returncode)
        self.assertIn("hidden-gate: N/A no holdout tests for job-a", self.lines(res))
        self.assertIn("hidden-gate: C-1 / FR-30 / FAIL", self.lines(res))

    def test_empty_manifest_dir_is_red(self):
        self.conf(local_dir=self.holdout)
        res = self.run_gate()
        self.assertEqual(1, res.returncode)
        self.assertNotIn("N/A", res.stdout)
        self.assertNotIn("PASS", res.stdout)

    def test_job_matches_by_issue(self):
        gate = load_gate()
        self.assertTrue(gate.is_this_job({"job": "x", "issue": 688}, "job-a", 688))
        self.assertTrue(gate.is_this_job({"job": "job-a"}, "job-a", None))
        self.assertFalse(gate.is_this_job({"job": "x", "issue": 1}, "job-a", 688))
        self.assertFalse(gate.is_this_job({"job": "x"}, "job-a", None))

    # AC7
    def test_manifest_defects_fail(self):
        self.manifest("job-a", "true", {"A-1": "FR-10"})
        self.manifest("no-runner", None, {"N-1": "FR-40"})
        self.manifest("needs-tool", "true", {"R-1": "FR-50"}, requires=["no-such-exe-cr096"])
        self.manifest("broken", raw="{not json")
        self.manifest("no-tests", "true", {})
        self.conf(local_dir=self.holdout)
        res = self.run_gate()
        self.assertEqual(1, res.returncode)
        out = self.lines(res)
        self.assertIn("hidden-gate: A-1 / FR-10 / PASS", out)
        self.assertIn("hidden-gate: N-1 / FR-40 / FAIL", out)
        self.assertIn("hidden-gate: R-1 / FR-50 / FAIL", out)
        self.assertIn("hidden-gate: broken / - / FAIL", out)
        self.assertIn("hidden-gate: no-tests / - / FAIL", out)
        self.assertEqual("hidden-gate: FAIL (4 failed of 5)", out[-1])
        junit = self.junit_dir(res)
        self.assertIn('message="runner missing"', (junit / "no-runner.xml").read_text())
        self.assertIn('message="requires missing: no-such-exe-cr096"', (junit / "needs-tool.xml").read_text())
        self.assertIn('message="bad manifest"', (junit / "broken.xml").read_text())

    def test_requires_present_runs(self):
        self.manifest("job-a", "true", {"A-1": "FR-10"}, requires=["bash"])
        self.conf(local_dir=self.holdout)
        self.assertEqual(0, self.run_gate().returncode)

    # AC8
    def test_product_dir_and_env_handoff(self):
        self.manifest("job-a", 'test -d "$TOOLAAH_PRODUCT_DIR/marker-dir"', {"A-1": "FR-10"})
        self.manifest("job-b", 'test "$CR096_VAR" = synthetic', {"B-1": "FR-20"}, env={"CR096_VAR": "synthetic"})
        self.conf(local_dir=self.holdout)
        res = self.run_gate()
        self.assertEqual(0, res.returncode, res.stdout)
        res = self.run_gate(worktree=self.other_wt)
        self.assertEqual(1, res.returncode)
        self.assertIn("hidden-gate: A-1 / FR-10 / FAIL", self.lines(res))
        self.assertIn("hidden-gate: B-1 / FR-20 / PASS", self.lines(res))

    # AC9
    def test_junit_location_and_content(self):
        self.manifest("job-a", "true", {"A-1": "FR-10", "A-2": "FR-11"})
        self.manifest("job-b", "false", {"B-1": "FR-20"})
        self.conf(local_dir=self.holdout)
        res = self.run_gate()
        junit = self.junit_dir(res).resolve()
        self.assertFalse(junit.is_relative_to(self.worktree.resolve()))
        self.assertTrue(junit.is_relative_to(self.tmpdir.resolve()))
        self.assertEqual(["job-a.xml", "job-b.xml"], sorted(p.name for p in junit.iterdir()))
        names = {}
        for stem in ("job-a", "job-b"):
            suite = ET.parse(junit / f"{stem}.xml").getroot()
            self.assertEqual("testsuite", suite.tag)
            names[stem] = sorted(c.get("name") for c in suite.iter("testcase"))
        self.assertEqual({"job-a": ["A-1", "A-2"], "job-b": ["B-1"]}, names)

    def test_junit_inside_worktree_is_red(self):
        self.manifest("job-a", "true", {"A-1": "FR-10"})
        self.conf(local_dir=self.holdout)
        self.env["TMPDIR"] = str(self.worktree)
        res = self.run_gate()
        self.assertEqual(1, res.returncode)
        self.assertNotIn("PASS", res.stdout)

    def test_usage(self):
        res = subprocess.run([sys.executable, str(GATE_SRC)], capture_output=True, text=True, env=self.env)
        self.assertEqual(2, res.returncode)
        self.assertIn("usage", res.stderr.lower())
        res = self.run_gate(worktree=Path(self.tmp.name) / "nope")
        self.assertEqual(2, res.returncode)


if __name__ == "__main__":
    unittest.main()
