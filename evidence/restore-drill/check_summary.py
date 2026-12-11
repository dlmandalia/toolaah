#!/usr/bin/env python3
"""U3.21 evidence: U3_21_evidence_summary_json_complete.

Usage: python3 evidence/restore-drill/check_summary.py [evidence_dir]
       python3 evidence/restore-drill/check_summary.py --self-test
Stdlib only. Reads summary.json, linux.log and windows.log from evidence_dir
(default: this script's directory), prints one PASS/FAIL line per check and a
final PASS/FAIL U3_21_evidence_summary_json_complete line, and exits non-zero
on any failure. --self-test checks in-memory bad variants of a valid template
(built with copy.deepcopy, as evidence/U0.6/check_schemas.py does).
"""
import copy
import json
import os
import re
import sys

TEST_ID = "U3_21_evidence_summary_json_complete"
KEYS = ["unit", "commit", "image_digests", "pass", "numbers"]
DRILLS = ["latest", "pitr"]
RTO_LIMIT_S = 1800
STEPS = ["info", "restore", "start", "recovery", "checks"]
COUNTS = ["total_s", "restored_last_seq", "standby_last_seq", "acked_txns_missing", "drill_exit"]
TEXTS = ["backup_label", "recovery_target"]
HASHES = ["restored_last_hash", "standby_last_hash"]
LSNS = ["standby_flush_lsn", "restored_replay_lsn"]
DRILL_KEYS = COUNTS + TEXTS + HASHES + LSNS + ["step_seconds", "rows"]
SHA_RE = re.compile(r"^[0-9a-f]{40}$")
DIGEST_RE = re.compile(r"^(?:[^@\s]+@)?sha256:[0-9a-f]{64}$")
HASH_RE = re.compile(r"^[0-9a-f]{64}$")
LSN_RE = re.compile(r"^[0-9A-Fa-f]{1,8}/[0-9A-Fa-f]{1,8}$")
EXIT_RE = re.compile(r"^exit=(-?[0-9]+)\s*$")


def is_number(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def unmarked_exits(text):
    """Line numbers of exit=<n> lines with n != 0 not followed by an expected: line."""
    lines = text.splitlines()
    bad = []
    for i, line in enumerate(lines):
        m = EXIT_RE.match(line)
        if not m or int(m.group(1)) == 0:
            continue
        nxt = lines[i + 1] if i + 1 < len(lines) else ""
        if not nxt.startswith("expected:"):
            bad.append(i + 1)
    return bad


def drill_problems(name, d):
    """Problems with the shape of numbers.<name>: missing keys, nulls and wrong types."""
    if not isinstance(d, dict):
        return ["numbers.%s is %r" % (name, d)]
    p = ["numbers.%s.%s missing" % (name, k) for k in DRILL_KEYS if k not in d]
    for k in COUNTS:
        if k in d and not is_number(d[k]):
            p.append("numbers.%s.%s is %r" % (name, k, d[k]))
    for k in TEXTS:
        if k in d and not (isinstance(d[k], str) and d[k]):
            p.append("numbers.%s.%s is %r" % (name, k, d[k]))
    for k in HASHES:
        if k in d and not (isinstance(d[k], str) and HASH_RE.match(d[k])):
            p.append("numbers.%s.%s is %r (want 64 hex)" % (name, k, d[k]))
    for k in LSNS:
        if k in d and not (isinstance(d[k], str) and LSN_RE.match(d[k])):
            p.append("numbers.%s.%s is %r (want X/Y)" % (name, k, d[k]))
    steps = d.get("step_seconds")
    if "step_seconds" in d:
        if not isinstance(steps, dict):
            p.append("numbers.%s.step_seconds is %r" % (name, steps))
        else:
            p += ["numbers.%s.step_seconds.%s is %r" % (name, s, steps.get(s))
                  for s in STEPS if not is_number(steps.get(s))]
    rows = d.get("rows")
    if "rows" in d:
        if not isinstance(rows, dict):
            p.append("numbers.%s.rows is %r" % (name, rows))
        else:
            for t, v in rows.items():
                if not (isinstance(v, dict) and is_number(v.get("restored")) and is_number(v.get("standby"))):
                    p.append("numbers.%s.rows.%s is %r" % (name, t, v))
    return p


def gate_problems(name, d):
    """Gate misses for numbers.<name> when pass is true."""
    if not isinstance(d, dict):
        return ["numbers.%s is %r" % (name, d)]
    p = []
    total = d.get("total_s")
    if not is_number(total) or total > RTO_LIMIT_S:
        p.append("%s total_s %r > %d" % (name, total, RTO_LIMIT_S))
    if d.get("restored_last_hash") != d.get("standby_last_hash"):
        p.append("%s restored_last_hash != standby_last_hash" % name)
    if d.get("restored_last_seq") != d.get("standby_last_seq"):
        p.append("%s restored_last_seq %r != standby_last_seq %r"
                 % (name, d.get("restored_last_seq"), d.get("standby_last_seq")))
    rows = d.get("rows")
    if not isinstance(rows, dict) or not rows:
        p.append("%s rows is empty" % name)
    else:
        for t, v in sorted(rows.items()):
            if not isinstance(v, dict) or v.get("restored") != v.get("standby"):
                p.append("%s rows.%s restored != standby" % (name, t))
    if d.get("acked_txns_missing") != 0:
        p.append("%s acked_txns_missing %r != 0" % (name, d.get("acked_txns_missing")))
    if d.get("drill_exit") != 0:
        p.append("%s drill_exit %r != 0" % (name, d.get("drill_exit")))
    return p


def evaluate(summary, logs):
    """Return [(check, problem or None)] for a summary dict and {name: text} logs."""
    out = []

    def add(name, problems):
        out.append((name, "; ".join(problems) if problems else None))

    if not isinstance(summary, dict):
        add("summary_is_object", ["summary.json is not a JSON object"])
        return out
    p = []
    extra = sorted(set(summary) - set(KEYS))
    if extra:
        p.append("extra keys %s" % extra)
    for k in KEYS:
        if k not in summary:
            p.append("missing key %s" % k)
        elif summary[k] is None or summary[k] in ("", [], {}):
            p.append("empty key %s" % k)
    add("summary_keys_exact", p)

    add("unit_is_U3.21", [] if summary.get("unit") == "U3.21" else ["unit is %r" % summary.get("unit")])
    commit = summary.get("commit")
    add("commit_is_full_sha", [] if isinstance(commit, str) and SHA_RE.match(commit)
        else ["commit %r is not 40 lowercase hex chars" % commit])

    digests = summary.get("image_digests")
    p = []
    if not isinstance(digests, list) or not digests:
        p.append("image_digests is empty or not a list")
    else:
        p += ["bad digest %r" % d for d in digests if not (isinstance(d, str) and DIGEST_RE.match(d))]
    add("image_digests_sha256", p)

    passed = summary.get("pass")
    add("pass_is_bool", [] if isinstance(passed, bool) else ["pass is %r" % passed])

    nums = summary.get("numbers")
    nums = nums if isinstance(nums, dict) else {}
    p = []
    if nums.get("rto_budget_s") != RTO_LIMIT_S:
        p.append("rto_budget_s is %r (want %d)" % (nums.get("rto_budget_s"), RTO_LIMIT_S))
    for name in DRILLS:
        if name not in nums:
            p.append("numbers.%s missing" % name)
        else:
            p += drill_problems(name, nums[name])
    add("numbers_required", p)

    p = []
    for name in ("linux.log", "windows.log"):
        if logs.get(name) is None:
            p.append("%s missing" % name)
    add("logs_present", p)

    p = []
    if passed is True:
        for name in DRILLS:
            p += gate_problems(name, nums.get(name))
        for name in ("linux.log", "windows.log"):
            bad = unmarked_exits(logs.get(name) or "")
            if bad:
                p.append("%s: non-zero exit without expected: at line %s" % (name, bad))
    add("pass_true_meets_gates", p)
    return out


def ok(results):
    return all(problem is None for _, problem in results)


def report(results):
    for name, problem in results:
        print("PASS %s" % name if problem is None else "FAIL %s: %s" % (name, problem))
    good = ok(results)
    print("%s %s" % ("PASS" if good else "FAIL", TEST_ID))
    return 0 if good else 1


def read(path):
    try:
        with open(path, encoding="utf-8") as f:
            return f.read()
    except OSError:
        return None


def run(evidence_dir):
    text = read(os.path.join(evidence_dir, "summary.json"))
    if text is None:
        return report([("summary_json_present", "no summary.json in %s" % evidence_dir)])
    try:
        summary = json.loads(text)
    except ValueError as e:
        return report([("summary_json_parses", str(e))])
    logs = {n: read(os.path.join(evidence_dir, n)) for n in ("linux.log", "windows.log")}
    return report(evaluate(summary, logs))


HASH_A = "ab" * 32


def drill_template(target, seq):
    return {
        "total_s": 640,
        "step_seconds": {"info": 3, "restore": 540, "start": 4, "recovery": 90, "checks": 3},
        "backup_label": "20261201-020000F",
        "recovery_target": target,
        "restored_last_seq": seq, "standby_last_seq": seq,
        "restored_last_hash": HASH_A, "standby_last_hash": HASH_A,
        "rows": {"event": {"restored": seq, "standby": seq}, "trade": {"restored": 12, "standby": 12}},
        "standby_flush_lsn": "0/3A000110", "restored_replay_lsn": "0/3A000110",
        "acked_txns_missing": 0,
        "drill_exit": 0,
    }


TEMPLATE = {
    "unit": "U3.21",
    "commit": "0123456789abcdef0123456789abcdef01234567",
    "image_digests": ["toolaah-postgres@sha256:" + "a" * 64, "sha256:" + "b" * 64],
    "pass": True,
    "numbers": {
        "rto_budget_s": 1800,
        "latest": drill_template("end-of-wal", 420),
        "pitr": drill_template("name:u2_24_20261201T020500Z", 400),
    },
}
LOG_OK = "date: x\n$ true\nexit=0\n$ getent hosts vps\nexit=2\nexpected: probe only\n"
LOGS_OK = {"linux.log": LOG_OK, "windows.log": LOG_OK}


def variants():
    """Yield (label, summary, logs) bad variants of TEMPLATE / LOGS_OK."""
    def mut(fn, logs=None):
        s = copy.deepcopy(TEMPLATE)
        fn(s)
        return s, copy.deepcopy(logs or LOGS_OK)

    def put(d, k, v):
        d[k] = v

    yield ("extra top-level key",) + mut(lambda s: s.update(env="x"))
    for k in KEYS:
        yield ("missing %s" % k,) + mut(lambda s, k=k: s.pop(k))
    for k, empty in (("unit", ""), ("commit", ""), ("image_digests", []), ("numbers", {}), ("pass", None)):
        yield ("empty %s" % k,) + mut(lambda s, k=k, e=empty: put(s, k, e))
    yield ("unit U3.10",) + mut(lambda s: put(s, "unit", "U3.10"))
    yield ("short commit",) + mut(lambda s: put(s, "commit", "0123456"))
    yield ("upper-case commit",) + mut(lambda s: put(s, "commit", "A" * 40))
    yield ("digest not sha256",) + mut(lambda s: put(s, "image_digests", ["toolaah-postgres:16"]))
    yield ("digest 63 hex",) + mut(lambda s: put(s, "image_digests", ["x@sha256:" + "a" * 63]))
    yield ("pass is a string",) + mut(lambda s: put(s, "pass", "true"))
    yield ("rto_budget_s 3600",) + mut(lambda s: put(s["numbers"], "rto_budget_s", 3600))
    yield ("missing numbers.rto_budget_s",) + mut(lambda s: s["numbers"].pop("rto_budget_s"))
    for d in DRILLS:
        yield ("missing numbers.%s" % d,) + mut(lambda s, d=d: s["numbers"].pop(d))
        yield ("null numbers.%s" % d,) + mut(lambda s, d=d: put(s["numbers"], d, None))
        for k in DRILL_KEYS:
            yield ("missing numbers.%s.%s" % (d, k),) + mut(lambda s, d=d, k=k: s["numbers"][d].pop(k))
            yield ("null numbers.%s.%s" % (d, k),) + mut(lambda s, d=d, k=k: put(s["numbers"][d], k, None))
        for k in COUNTS:
            yield ("string numbers.%s.%s" % (d, k),) + mut(lambda s, d=d, k=k: put(s["numbers"][d], k, "5"))
        for st in STEPS:
            yield ("missing numbers.%s.step_seconds.%s" % (d, st),) + mut(
                lambda s, d=d, st=st: s["numbers"][d]["step_seconds"].pop(st))
        yield ("%s rows entry not a number" % d,) + mut(
            lambda s, d=d: put(s["numbers"][d]["rows"], "event", {"restored": None, "standby": 1}))
        yield ("%s hash not 64 hex" % d,) + mut(lambda s, d=d: put(s["numbers"][d], "standby_last_hash", "ab"))
        yield ("%s LSN not X/Y" % d,) + mut(lambda s, d=d: put(s["numbers"][d], "restored_replay_lsn", "58720528"))
        yield ("pass true, %s total_s 1801" % d,) + mut(lambda s, d=d: put(s["numbers"][d], "total_s", 1801))
        yield ("pass true, %s hash differs" % d,) + mut(
            lambda s, d=d: put(s["numbers"][d], "restored_last_hash", "cd" * 32))
        yield ("pass true, %s seq differs" % d,) + mut(
            lambda s, d=d: put(s["numbers"][d], "restored_last_seq", s["numbers"][d]["standby_last_seq"] - 1))
        yield ("pass true, %s rows differ" % d,) + mut(
            lambda s, d=d: put(s["numbers"][d]["rows"], "trade", {"restored": 11, "standby": 12}))
        yield ("pass true, %s rows empty" % d,) + mut(lambda s, d=d: put(s["numbers"][d], "rows", {}))
        yield ("pass true, %s acked_txns_missing 1" % d,) + mut(
            lambda s, d=d: put(s["numbers"][d], "acked_txns_missing", 1))
        yield ("pass true, %s drill_exit 30" % d,) + mut(lambda s, d=d: put(s["numbers"][d], "drill_exit", 30))
    for name in ("linux.log", "windows.log"):
        logs = dict(LOGS_OK)
        logs[name] = LOG_OK + "$ bash deploy/restore-drill/restore-drill.sh\nexit=21\n"
        yield ("pass true, %s unmarked exit=21" % name,) + mut(lambda s: None, logs)
        logs = dict(LOGS_OK)
        del logs[name]
        yield ("%s missing" % name,) + mut(lambda s: None, logs)


def self_test():
    failures = 0
    if ok(evaluate(copy.deepcopy(TEMPLATE), copy.deepcopy(LOGS_OK))):
        print("PASS template accepted")
    else:
        failures += 1
        print("FAIL template rejected: %s" % [r for r in evaluate(TEMPLATE, LOGS_OK) if r[1]])
    for label, s, logs in variants():
        if ok(evaluate(s, logs)):
            failures += 1
            print("FAIL bad variant accepted: %s" % label)
        else:
            print("PASS rejects %s" % label)
    print("%s %s --self-test" % ("FAIL" if failures else "PASS", TEST_ID))
    return 1 if failures else 0


def main(argv):
    if argv == ["--self-test"]:
        return self_test()
    if len(argv) > 1:
        print("usage: check_summary.py [evidence_dir] | --self-test", file=sys.stderr)
        return 2
    return run(argv[0] if argv else os.path.dirname(os.path.abspath(__file__)))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
