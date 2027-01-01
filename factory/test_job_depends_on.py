#!/usr/bin/env python3
"""Tests for depends_on resolution of U-id and CR-id issues.
Run: python3 factory/test_job_depends_on.py [path/to/job]
"""
import ast
import importlib.machinery
import importlib.util
import sys
from pathlib import Path

JOB = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent / "bin" / "job"
loader = importlib.machinery.SourceFileLoader("jobmod", str(JOB))
spec = importlib.util.spec_from_loader("jobmod", loader)
jm = importlib.util.module_from_spec(spec)
loader.exec_module(jm)

FAILS = []
COUNT = 0


def check(name, cond, detail=""):
    global COUNT
    COUNT += 1
    print(("PASS " if cond else "FAIL ") + name + (f" ({detail})" if detail and not cond else ""))
    if not cond:
        FAILS.append(name)


def issue(n, title, state):
    return {"number": n, "title": title, "state": state}


D = "\u2014"
ISSUES = [
    issue(1, "U1.2 closed unit", "CLOSED"),
    issue(2, "U1.3 open unit", "OPEN"),
    issue(3, "U1.4 merged job", "OPEN"),
    issue(4, f"CR-215 {D} closed change", "CLOSED"),
    issue(5, f"CR-217 {D} open change", "OPEN"),
    issue(6, f"CR-218 {D} merged job", "OPEN"),
    issue(7, "CR-217 follow-up: closed earlier work", "CLOSED"),
    issue(8, "CR-300 follow-up: only a follow-up exists", "CLOSED"),
]
JOBS = {3: {"stage": "merged"}, 6: {"stage": "merged"}}
DEPS = ["U1.2", "U1.3", "U1.4", "CR-215", "CR-217", "CR-218", "CR-300", "CR-999"]
F = chr(96) * 3
BODY = F + "meta\ndepends_on:\n" + "".join("  - " + d + "\n" for d in DEPS) + F + "\n"
jm.fetch_issue = lambda number: {"body": BODY}


def queue_check(jobs):
    """Execute the dependency-resolution part of cmd_queue itself."""
    tree = ast.parse(JOB.read_text(encoding="utf-8"))
    fn = next(n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name == "cmd_queue")
    start = next(i for i, n in enumerate(fn.body) if isinstance(n, ast.Assign)
                 and any(isinstance(t, ast.Name) and t.id == "uid_issue" for t in n.targets))
    end = next(i for i, n in enumerate(fn.body) if isinstance(n, ast.FunctionDef) and n.name == "is_merged")
    env = dict(jm.__dict__)
    env.update(all_issues=ISSUES, jobs=jobs)
    mod = ast.Module(body=fn.body[start:end + 1], type_ignores=[])
    exec(compile(mod, str(JOB), "exec"), env)
    return env["is_merged"]


unmet = jm.unmet_deps(100, all_issues=ISSUES, jobs=JOBS)
q = queue_check(JOBS)
for name, done in [
    ("unmet_deps", lambda d: d not in unmet),
    ("cmd_queue", q),
]:
    check(name + ": closed U-id is merged", done("U1.2"), unmet)
    check(name + ": open U-id still waits", not done("U1.3"), unmet)
    check(name + ": U-id with merged job is merged", done("U1.4"), unmet)
    check(name + ": closed CR-id is merged", done("CR-215"), unmet)
    check(name + ": open CR-id still waits despite closed follow-up", not done("CR-217"), unmet)
    check(name + ": CR-id with merged job is merged", done("CR-218"), unmet)
    check(name + ": follow-up alone does not satisfy CR-id", not done("CR-300"), unmet)
    check(name + ": unknown CR-id still waits", not done("CR-999"), unmet)

check("uid_of remains limited to U-ids",
      jm.uid_of("U1.2 unit") == "U1.2" and jm.uid_of(f"CR-215 {D} change") is None)

print(f"{COUNT - len(FAILS)}/{COUNT} passed")
sys.exit(1 if FAILS else 0)
