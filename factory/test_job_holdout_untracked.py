#!/usr/bin/env python3
"""Tests for job advance ignoring only the current job's launcher holdout folder.
Lakshmana 31-12, ADR-052 addendum (#1006). Run: python3 factory/test_job_holdout_untracked.py [path/to/job]
"""
import importlib.machinery
import importlib.util
import subprocess
import sys
import tempfile
from pathlib import Path

JOB = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent / "bin" / "job"
loader = importlib.machinery.SourceFileLoader("jobmod", str(JOB))
spec = importlib.util.spec_from_loader("jobmod", loader)
jm = importlib.util.module_from_spec(spec)
loader.exec_module(jm)

FAILS = []


def check(name, cond, detail=""):
    print(("PASS " if cond else "FAIL ") + name + (f" ({detail})" if detail and not cond else ""))
    if not cond:
        FAILS.append(name)


def g(wt, *args):
    subprocess.run(["git", *args], cwd=wt, check=True, capture_output=True)


def setup(tmp, holdout_md):
    wt = Path(tmp) / "wt"
    (wt / "tests" / "e2e" / "tracked_mod").mkdir(parents=True)
    (wt / "tests" / "e2e" / "tracked_mod" / "mod.rs").write_text("// tracked\n")
    (wt / "src.rs").write_text("fn main() {}\n")
    g(wt, "init", "-q")
    g(wt, "add", "-A")
    g(wt, "-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "base")
    jobs = Path(tmp) / "jobs"
    (jobs / "j1").mkdir(parents=True)
    if holdout_md is not None:
        (jobs / "j1" / "holdout.md").write_text(holdout_md)
    jm.JOBS = jobs
    return wt, {"id": "j1", "worktree": str(wt)}


def put(wt, rel, text="x\n"):
    p = wt / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text)


MD = "STATUS: READY\n\n- Module: `tests/e2e/cr_214_pc_boot/`, with mod.rs. The build script registers it.\n"

with tempfile.TemporaryDirectory() as t:
    wt, job = setup(t, MD)
    put(wt, "tests/e2e/cr_214_pc_boot/mod.rs")
    put(wt, "tests/e2e/cr_214_pc_boot/tests_static.rs")
    check("own holdout folder untracked does not block", jm.blocking_changes(job) == [], jm.blocking_changes(job))

with tempfile.TemporaryDirectory() as t:
    wt, job = setup(t, MD)
    put(wt, "tests/e2e/cr_214_pc_boot/mod.rs")
    put(wt, "notes.txt")
    check("other untracked file still blocks", jm.blocking_changes(job) == ["?? notes.txt"], jm.blocking_changes(job))

with tempfile.TemporaryDirectory() as t:
    wt, job = setup(t, MD)
    put(wt, "tests/e2e/cr_214_pc_boot/mod.rs")
    put(wt, "tests/e2e/cr_999_other/mod.rs")
    check("another job's holdout folder still blocks", len(jm.blocking_changes(job)) == 1, jm.blocking_changes(job))

with tempfile.TemporaryDirectory() as t:
    wt, job = setup(t, MD)
    put(wt, "tests/e2e/cr_214_pc_boot_extra/mod.rs")
    check("sibling folder with same prefix still blocks", len(jm.blocking_changes(job)) == 1, jm.blocking_changes(job))

with tempfile.TemporaryDirectory() as t:
    wt, job = setup(t, MD)
    (wt / "src.rs").write_text("fn main() { changed(); }\n")
    check("modified tracked file still blocks", jm.blocking_changes(job) == [" M src.rs"], jm.blocking_changes(job))

with tempfile.TemporaryDirectory() as t:
    wt, job = setup(t, MD)
    (wt / "tests" / "e2e" / "tracked_mod" / "mod.rs").write_text("// changed\n")
    check("modified tracked test still blocks", len(jm.blocking_changes(job)) == 1, jm.blocking_changes(job))

with tempfile.TemporaryDirectory() as t:
    wt, job = setup(t, None)
    put(wt, "tests/e2e/cr_214_pc_boot/mod.rs")
    check("no holdout.md: untracked holdout-like folder still blocks", len(jm.blocking_changes(job)) == 1, jm.blocking_changes(job))

with tempfile.TemporaryDirectory() as t:
    wt, job = setup(t, "STATUS: READY\n\n- Module: `crates/toolaah-core-bin/`, not a holdout root.\n- Module: tests/e2e/../src/\n")
    put(wt, "crates/toolaah-core-bin/x.rs")
    check("Module outside tests/e2e|golden|ai-fixtures is not ignored", len(jm.blocking_changes(job)) == 1, jm.blocking_changes(job))
    check("path with .. is not accepted", jm.holdout_dirs(job) == [], jm.holdout_dirs(job))

with tempfile.TemporaryDirectory() as t:
    wt, job = setup(t, "STATUS: READY\n\n- Module: tests/e2e/cr_209_wa_bridge/ (mod.rs, fakes.rs). No backticks.\n")
    put(wt, "tests/e2e/cr_209_wa_bridge/mod.rs")
    check("Module line without backticks is recognised", jm.blocking_changes(job) == [], jm.blocking_changes(job))

with tempfile.TemporaryDirectory() as t:
    wt, job = setup(t, MD)
    put(wt, "tests/e2e/cr_214_pc_boot/mod.rs")
    put(wt, "staged.rs")
    g(wt, "add", "staged.rs")
    check("staged new file still blocks", jm.blocking_changes(job) == ["A  staged.rs"], jm.blocking_changes(job))

print(f"{len(FAILS)} failed")
sys.exit(1 if FAILS else 0)
