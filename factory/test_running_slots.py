#!/usr/bin/env python3
"""CR-084: running() counts only live runners/<issue>.pid (kill -0)."""
from __future__ import annotations

import importlib.machinery
import importlib.util
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

JOB_SRC = Path(__file__).resolve().parent / "bin" / "job"


def load_job():
    name = "factory_job_cr084"
    loader = importlib.machinery.SourceFileLoader(name, str(JOB_SRC))
    spec = importlib.util.spec_from_loader(name, loader)
    mod = importlib.util.module_from_spec(spec)
    sys.modules[name] = mod
    loader.exec_module(mod)
    return mod


class RunningSlots(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.runners = Path(self.tmp.name)
        os.environ["TOOLAAH_RUNNERS"] = str(self.runners)
        self.job = load_job()

    def tearDown(self):
        self.tmp.cleanup()

    def _job(self, issue, stage="build", jid=None):
        return {"id": jid or f"job-{issue}", "issue": issue, "stage": stage}

    def _pidfile(self, issue, pid):
        (self.runners / f"{issue}.pid").write_text(f"{pid} /tmp/log-{issue}\n")

    def test_live_pid_counts(self):
        j = self._job(101, "build")
        self._pidfile(101, os.getpid())
        self.assertEqual([j], self.job.running([j]))

    def test_dead_pidfile_does_not_count(self):
        proc = subprocess.Popen(["sleep", "30"])
        pid = proc.pid
        proc.kill()
        proc.wait()
        j = self._job(102, "build")
        self._pidfile(102, pid)
        self.assertEqual([], self.job.running([j]))

    def test_missing_pidfile_does_not_count(self):
        j = self._job(103, "intake")
        self.assertEqual([], self.job.running([j]))

    def test_mixed_only_live(self):
        live = self._job(201, "spec")
        dead = self._job(202, "build")
        waiting = self._job(203, "needs-human")
        self._pidfile(201, os.getpid())
        proc = subprocess.Popen(["sleep", "30"])
        pid = proc.pid
        proc.kill()
        proc.wait()
        self._pidfile(202, pid)
        got = self.job.running([live, dead, waiting])
        self.assertEqual([live], got)


if __name__ == "__main__":
    unittest.main()
