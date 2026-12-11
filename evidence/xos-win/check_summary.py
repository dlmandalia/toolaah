#!/usr/bin/env python3
"""U3.09 evidence: check evidence/xos-win/ against 04-lld/03-w3.md §1.3 and the AT ids.

Usage: python3 evidence/xos-win/check_summary.py [evidence_dir] [repo_root]
evidence_dir defaults to this script's directory, repo_root to the repo root.
Stdlib only. Prints one `PASS|FAIL|PENDING <name>: <reason>` line per check.
Exit: 0 all PASS; 1 any FAIL; 2 no FAIL but at least one PENDING.
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
EVIDENCE = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else HERE)
ROOT = os.path.abspath(sys.argv[2] if len(sys.argv) > 2 else os.path.join(HERE, "..", ".."))
XOS_LINUX = os.path.join(ROOT, "evidence", "xos-linux", "summary.json")

KEYS = {"unit", "commit", "image_digests", "pass", "numbers"}
NUMBERS = {
    "windows": ("tests_run", "tests_passed", "wall_s"),
    "linux": ("tests_run", "tests_passed", "e2e_run", "e2e_passed", "wall_s"),
}
SHA_RE = re.compile(r"^[0-9a-f]{40}$")
DIGEST_RE = re.compile(r"^sha256:[0-9a-f]{64}$")
COMMIT_RE = re.compile(r"^commit:\s*(\S+)")
START_RE = re.compile(r"^(\$|PS>) ")
EXIT_RE = re.compile(r"^exit=(-?\d+)\s*$")
RESULTS = []


def report(status, name, reason):
    RESULTS.append(status)
    print(f"{status} {name}: {reason}")


def read_text(path):
    with open(path, "rb") as f:
        raw = f.read()
    if raw.startswith((b"\xff\xfe", b"\xfe\xff")):
        return raw.decode("utf-16")
    return raw.decode("utf-8-sig", errors="replace")


def parse_log(path):
    """Header commit, command blocks (start lines, exit code) and every exit= value."""
    text = read_text(path)
    commit, blocks, exits, starts = None, [], [], []
    for line in text.splitlines():
        if not blocks and not starts and commit is None:
            m = COMMIT_RE.match(line)
            if m:
                commit = m.group(1)
                continue
        if START_RE.match(line):
            starts.append(line)
            continue
        m = EXIT_RE.match(line)
        if m:
            code = int(m.group(1))
            exits.append(code)
            if starts:
                blocks.append((starts, code))
                starts = []
    return {"commit": commit, "blocks": blocks, "exits": exits}


def is_number(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool) and v >= 0


def load_summary(path):
    if not os.path.isfile(path):
        return None, f"{os.path.basename(path)} missing"
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f), None
    except (OSError, ValueError) as e:
        return None, f"{os.path.basename(path)} is not valid JSON ({e})"


def check_complete(summary, logs):
    why = []
    keys = set(summary) if isinstance(summary, dict) else set()
    if not isinstance(summary, dict):
        return ["summary.json is not a JSON object"]
    why += [f"missing key {k}" for k in sorted(KEYS - keys)]
    why += [f"extra key {k}" for k in sorted(keys - KEYS)]
    passed = summary.get("pass")
    for k in sorted(KEYS & keys):
        v = summary[k]
        if v is None or v == "" or v == {} or (v == [] and not (k == "image_digests" and passed is False)):
            why.append(f"key {k} is empty")
    if "unit" in keys and summary["unit"] != "U3.09":
        why.append(f"unit {summary['unit']!r} is not 'U3.09'")
    commit = summary.get("commit")
    if "commit" in keys and not (isinstance(commit, str) and SHA_RE.match(commit)):
        why.append(f"commit {commit!r} is not 40 lowercase hex")
    if "pass" in keys and not isinstance(passed, bool):
        why.append(f"pass {passed!r} is not a boolean")
    digests = summary.get("image_digests")
    if "image_digests" in keys:
        if not isinstance(digests, list):
            why.append("image_digests is not a list")
        else:
            why += [f"digest {d!r} does not match ^sha256:[0-9a-f]{{64}}$"
                    for d in digests if not (isinstance(d, str) and DIGEST_RE.match(d))]
    numbers = summary.get("numbers")
    if "numbers" in keys:
        for side, names in NUMBERS.items():
            block = numbers.get(side) if isinstance(numbers, dict) else None
            for n in names:
                v = block.get(n) if isinstance(block, dict) else None
                if not is_number(v):
                    why.append(f"numbers.{side}.{n} is missing or not a non-negative number")
    gate = True
    for name, log in logs.items():
        if log is None:
            why.append(f"{name} missing")
            gate = False
            continue
        if log["commit"] != commit:
            why.append(f"{name} commit: {log['commit']} != summary.commit {commit}")
        if not log["blocks"]:
            why.append(f"{name} has no command block")
            gate = False
        bad = [c for c in log["exits"] if c != 0]
        if bad:
            gate = False
            if passed is True:
                why.append(f"pass is true but {name} has non-zero exit= ({', '.join(map(str, bad))})")
    if passed is False and gate:
        why.append("pass is false but both logs have command blocks and every exit= is 0")
    return why


def check_nfr4(summary):
    why = []
    if summary.get("pass") is not True:
        why.append("pass is not true")
    numbers = summary.get("numbers") if isinstance(summary.get("numbers"), dict) else {}
    w = numbers.get("windows") if isinstance(numbers.get("windows"), dict) else {}
    lx = numbers.get("linux") if isinstance(numbers.get("linux"), dict) else {}
    if w.get("tests_run") != lx.get("tests_run"):
        why.append(f"tests_run windows {w.get('tests_run')} != linux {lx.get('tests_run')}")
    for side, b in (("windows", w), ("linux", lx)):
        if b.get("tests_passed") != b.get("tests_run"):
            why.append(f"{side} tests_passed {b.get('tests_passed')} != tests_run {b.get('tests_run')}")
    run, ok = lx.get("e2e_run"), lx.get("e2e_passed")
    if not (is_number(run) and run > 0 and ok == run):
        why.append(f"linux e2e_passed {ok} / e2e_run {run} (want equal and > 0)")
    return why


def check_nfr20(summary, linux):
    why = []
    if linux is None or not any(code == 0 and any("pin-check.sh" in s for s in starts)
                                for starts, code in linux["blocks"]):
        why.append("linux.log has no pin-check.sh block with exit=0")
    digests = summary.get("image_digests")
    if not digests:
        why.append("image_digests is empty")
    if not os.path.isfile(XOS_LINUX):
        return why, False
    other, err = load_summary(XOS_LINUX)
    if err or not isinstance(other, dict) or not isinstance(other.get("image_digests"), list):
        why.append(f"evidence/xos-linux/summary.json unusable: {err or 'no image_digests list'}")
        return why, True
    mine, theirs = set(digests or []), set(other["image_digests"])
    if mine != theirs:
        why.append("digests differ from evidence/xos-linux/summary.json: only xos-win "
                   f"{sorted(mine - theirs)}; only xos-linux {sorted(theirs - mine)}")
    return why, True


def main():
    summary, err = load_summary(os.path.join(EVIDENCE, "summary.json"))
    logs = {}
    for name in ("windows.log", "linux.log"):
        path = os.path.join(EVIDENCE, name)
        logs[name] = parse_log(path) if os.path.isfile(path) else None

    if summary is None:
        report("FAIL", "U3_09_evidence_summary_json_complete", err)
        report("FAIL", "AT-NFR-4-a", err)
        report("FAIL", "AT-NFR-20-a", err)
    else:
        why = check_complete(summary, logs)
        report("FAIL" if why else "PASS", "U3_09_evidence_summary_json_complete",
               "; ".join(why) if why else "keys, commit, digests, numbers, logs and pass agree")
        if not isinstance(summary, dict):
            summary = {}
        why = check_nfr4(summary)
        report("FAIL" if why else "PASS", "AT-NFR-4-a",
               "; ".join(why) if why else "same tests_run on Windows and WSL2, all passed, e2e green")
        why, compared = check_nfr20(summary, logs["linux.log"])
        absent = "evidence/xos-linux/summary.json absent; digests not compared"
        if why:
            report("FAIL", "AT-NFR-20-a", "; ".join(why + ([] if compared else [absent])))
        elif not compared:
            report("PENDING", "AT-NFR-20-a", absent)
        else:
            report("PASS", "AT-NFR-20-a", "pin-check exit=0; digests equal evidence/xos-linux/summary.json")

    if "FAIL" in RESULTS:
        return 1
    return 2 if "PENDING" in RESULTS else 0


if __name__ == "__main__":
    sys.exit(main())
