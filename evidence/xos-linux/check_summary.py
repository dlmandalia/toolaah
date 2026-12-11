#!/usr/bin/env python3
"""U3.08 evidence: check summary.json against linux.log and windows.log.

Usage: python3 evidence/xos-linux/check_summary.py [evidence_dir]
evidence_dir defaults to this script's directory. Stdlib only, plus `git` to
resolve each log's checkout sha in the repo holding this script. This is the test
U3_08_evidence_summary_json_complete: it prints one PASS line, or one FAIL line
per problem, and exits non-zero on any failure (04-lld/03-w3.md §1 rule 3).
"""
import json
import os
import re
import subprocess
import sys

TEST = "U3_08_evidence_summary_json_complete"
KEYS = {"unit", "commit", "image_digests", "pass", "numbers"}
NUMBERS = ("tests_total", "tests_failed", "wall_s")
LOGS = ("linux.log", "windows.log")
SHA = re.compile(r"^[0-9a-f]{40}$")
DIGEST = re.compile(r"^\S+@sha256:[0-9a-f]{64}$")
EXIT = re.compile(r"^exit=(-?\d+)\s*$")
CHECKOUT = re.compile(r"^checkout:\s*(\S+)")
AT_NFR_4_A = re.compile(r"(\bPASS\b.*\bat_nfr_4_a\b)|(\bat_nfr_4_a\b.*\.\.\. ok\b)")

HERE = os.path.dirname(os.path.abspath(__file__))
DIR = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else HERE)
PROBLEMS = []


def fail(reason):
    PROBLEMS.append(reason)


def is_number(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def resolve(short):
    """Full sha of `short` in the repo holding this script, or None."""
    try:
        out = subprocess.run(
            ["git", "-C", HERE, "rev-parse", "--verify", "--quiet", short + "^{commit}"],
            capture_output=True, text=True, check=False,
        )
    except OSError:
        return None
    return out.stdout.strip() if out.returncode == 0 else None


def read_log(name):
    path = os.path.join(DIR, name)
    if not os.path.isfile(path):
        fail(f"{name} missing")
        return None
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read().splitlines()


def load_summary():
    path = os.path.join(DIR, "summary.json")
    if not os.path.isfile(path):
        fail("summary.json missing")
        return None
    try:
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
    except (OSError, ValueError) as e:
        fail(f"summary.json does not parse: {e}")
        return None
    if not isinstance(data, dict):
        fail("summary.json is not a JSON object")
        return None
    return data


def check_keys(s):
    missing = sorted(KEYS - set(s))
    extra = sorted(set(s) - KEYS)
    if missing:
        fail(f"summary.json missing keys {missing}")
    if extra:
        fail(f"summary.json has extra keys {extra}")


def check_commit(s, logs):
    commit = s.get("commit")
    if not isinstance(commit, str) or not SHA.match(commit):
        fail(f"commit {commit!r} is not a 40-hex sha")
        return
    for name, lines in logs.items():
        if lines is None:
            continue
        shas = [m.group(1) for m in map(CHECKOUT.match, lines) if m]
        if not shas:
            fail(f"{name} has no checkout: header line")
        elif not (len(shas[0]) >= 7 and commit.startswith(shas[0])):
            fail(f"{name} checkout {shas[0]} is not a prefix of commit {commit}")
        elif resolve(shas[0]) != commit:
            fail(f"{name} checkout {shas[0]} does not resolve to commit {commit} in this repo")


def check_digests(s):
    digests = s.get("image_digests")
    if not isinstance(digests, list) or not digests:
        fail("image_digests is not a non-empty list")
        return
    for d in digests:
        if not isinstance(d, str) or not DIGEST.match(d):
            fail(f"image_digests entry {d!r} is not <image>@sha256:<64 hex>")
    if len(set(map(str, digests))) != len(digests):
        fail("image_digests has duplicates")


def check_numbers(s):
    numbers = s.get("numbers")
    if not isinstance(numbers, dict):
        fail("numbers is not an object")
        return None
    ok = True
    for k in NUMBERS:
        if not is_number(numbers.get(k)):
            fail(f"numbers.{k} missing or not numeric")
            ok = False
    return numbers if ok else None


def collect_exits(logs):
    exits = []
    for name, lines in logs.items():
        if lines is None:
            continue
        found = [int(m.group(1)) for m in map(EXIT.match, lines) if m]
        if not found:
            fail(f"{name} has no exit=<n> line")
        exits += found
    return exits


def check_pass(s, numbers, exits, linux):
    passed = s.get("pass")
    if not isinstance(passed, bool):
        fail(f"pass {passed!r} is not a boolean")
        return
    if numbers is None:
        return
    nonzero = [e for e in exits if e != 0]
    failed = numbers["tests_failed"]
    if passed:
        if nonzero:
            fail(f"pass is true but logs have non-zero exits {nonzero}")
        if failed != 0:
            fail(f"pass is true but numbers.tests_failed is {failed}")
        if linux is not None:
            if not any(AT_NFR_4_A.search(l) for l in linux):
                fail("pass is true but linux.log shows no passing at_nfr_4_a")
            if not any("PASS AT-NFR-20-a" in l for l in linux):
                fail("pass is true but linux.log has no PASS AT-NFR-20-a")
    elif not nonzero and not failed > 0:
        fail("pass is false but every exit is 0 and numbers.tests_failed is 0")


def main():
    logs = {name: read_log(name) for name in LOGS}
    s = load_summary()
    if s is not None:
        check_keys(s)
        if s.get("unit") != "U3.08":
            fail(f"unit {s.get('unit')!r} is not 'U3.08'")
        check_commit(s, logs)
        check_digests(s)
        numbers = check_numbers(s)
        exits = collect_exits(logs)
        check_pass(s, numbers, exits, logs["linux.log"])
    if PROBLEMS:
        for p in PROBLEMS:
            print(f"FAIL {TEST}: {p}")
        return 1
    print(f"PASS {TEST}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
