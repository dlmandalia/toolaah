#!/usr/bin/env python3
"""U3.10 evidence: U3_10_evidence_summary_json_complete.

Usage: python3 evidence/drill-promote/check_summary.py [evidence_dir]
       python3 evidence/drill-promote/check_summary.py --self-test
Stdlib only. Reads summary.json, linux.log and windows.log from evidence_dir
(default: this script's directory), prints one PASS/FAIL line per check and a
final PASS/FAIL U3_10_evidence_summary_json_complete line, and exits non-zero
on any failure. --self-test checks in-memory bad variants of a valid template
(built with copy.deepcopy, as evidence/U0.6/check_schemas.py does).
"""
import copy
import json
import os
import re
import sys

TEST_ID = "U3_10_evidence_summary_json_complete"
KEYS = ["unit", "commit", "image_digests", "pass", "numbers"]
RTO_LIMIT_S = 1800
MIN_ACKED = 20  # spec Requirement 5: N >= 20 acked writes
COUNTS = ["rto_total_s", "rto_fence_s", "rto_promote_s", "rto_switch_s",
          "acked_txns_written", "acked_txns_lost"]
LSNS = ["restart_primary_wal_end_lsn", "restart_standby_flush_lsn"]
REFUSED = "restart_writes_refused_before_lsn_ok"
SHA_RE = re.compile(r"^[0-9a-f]{40}$")
DIGEST_RE = re.compile(r"^(?:[^@\s]+@)?sha256:[0-9a-f]{64}$")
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

    add("unit_is_U3.10", [] if summary.get("unit") == "U3.10" else ["unit is %r" % summary.get("unit")])
    commit = summary.get("commit")
    add("commit_is_full_sha", [] if isinstance(commit, str) and SHA_RE.match(commit)
        else ["commit %r is not 40 hex chars" % commit])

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
    for k in COUNTS:
        if not is_number(nums.get(k)):
            p.append("%s is %r" % (k, nums.get(k)))
    for k in LSNS:
        v = nums.get(k)
        if not (isinstance(v, str) and LSN_RE.match(v)):
            p.append("%s is %r (want X/Y)" % (k, v))
    if not isinstance(nums.get(REFUSED), bool):
        p.append("%s is %r" % (REFUSED, nums.get(REFUSED)))
    add("numbers_required", p)

    p = []
    for name in ("linux.log", "windows.log"):
        if logs.get(name) is None:
            p.append("%s missing" % name)
    add("logs_present", p)

    p = []
    if passed is True:
        rto = nums.get("rto_total_s")
        if not is_number(rto) or rto > RTO_LIMIT_S:
            p.append("rto_total_s %r > %d" % (rto, RTO_LIMIT_S))
        if nums.get("acked_txns_lost") != 0:
            p.append("acked_txns_lost %r != 0" % nums.get("acked_txns_lost"))
        written = nums.get("acked_txns_written")
        if not is_number(written) or written < MIN_ACKED:
            p.append("acked_txns_written %r < %d" % (written, MIN_ACKED))
        if nums.get(REFUSED) is not True:
            p.append("%s is not true" % REFUSED)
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


TEMPLATE = {
    "unit": "U3.10",
    "commit": "0123456789abcdef0123456789abcdef01234567",
    "image_digests": ["toolaah-postgres@sha256:" + "a" * 64, "sha256:" + "b" * 64],
    "pass": True,
    "numbers": {
        "rto_total_s": 412, "rto_fence_s": 6, "rto_promote_s": 4, "rto_switch_s": 402,
        "acked_txns_written": 20, "acked_txns_lost": 0,
        "restart_primary_wal_end_lsn": "0/3A000110", "restart_standby_flush_lsn": "0/3A000110",
        "restart_writes_refused_before_lsn_ok": True,
    },
}
LOG_OK = "date: x\n$ true\nexit=0\n$ pg_isready -h pc\nexit=2\nexpected: primary is down\n"
LOGS_OK = {"linux.log": LOG_OK, "windows.log": LOG_OK}


def variants():
    """Yield (label, summary, logs) bad variants of TEMPLATE / LOGS_OK."""
    def mut(fn, logs=None):
        s = copy.deepcopy(TEMPLATE)
        fn(s)
        return s, copy.deepcopy(logs or LOGS_OK)

    yield ("extra top-level key",) + mut(lambda s: s.update(env="x"))
    for k in KEYS:
        yield ("missing %s" % k,) + mut(lambda s, k=k: s.pop(k))
    for k, empty in (("unit", ""), ("commit", ""), ("image_digests", []), ("numbers", {}), ("pass", None)):
        yield ("empty %s" % k,) + mut(lambda s, k=k, e=empty: s.__setitem__(k, e))
    yield ("unit U3.11",) + mut(lambda s: s.__setitem__("unit", "U3.11"))
    yield ("short commit",) + mut(lambda s: s.__setitem__("commit", "0123456"))
    yield ("upper-case commit",) + mut(lambda s: s.__setitem__("commit", "A" * 40))
    yield ("digest not sha256",) + mut(lambda s: s.__setitem__("image_digests", ["toolaah-core:latest"]))
    yield ("digest 63 hex",) + mut(lambda s: s.__setitem__("image_digests", ["x@sha256:" + "a" * 63]))
    yield ("pass is a string",) + mut(lambda s: s.__setitem__("pass", "true"))
    for k in COUNTS + LSNS + [REFUSED]:
        yield ("missing numbers.%s" % k,) + mut(lambda s, k=k: s["numbers"].pop(k))
        yield ("null numbers.%s" % k,) + mut(lambda s, k=k: s["numbers"].__setitem__(k, None))
    for k in COUNTS:
        yield ("string numbers.%s" % k,) + mut(lambda s, k=k: s["numbers"].__setitem__(k, "5"))
    yield ("LSN not X/Y",) + mut(lambda s: s["numbers"].__setitem__(LSNS[0], "58720528"))
    yield ("pass true, rto_total_s 1801",) + mut(lambda s: s["numbers"].__setitem__("rto_total_s", 1801))
    yield ("pass true, acked_txns_lost 1",) + mut(lambda s: s["numbers"].__setitem__("acked_txns_lost", 1))
    yield ("pass true, acked_txns_written 0",) + mut(lambda s: s["numbers"].__setitem__("acked_txns_written", 0))
    yield ("pass true, acked_txns_written 19",) + mut(
        lambda s: s["numbers"].__setitem__("acked_txns_written", MIN_ACKED - 1))
    yield ("pass true, writes not refused",) + mut(lambda s: s["numbers"].__setitem__(REFUSED, False))
    for name in ("linux.log", "windows.log"):
        logs = dict(LOGS_OK)
        logs[name] = LOG_OK + "$ curl -X POST /v1/x\nexit=22\n"
        yield ("pass true, %s unmarked exit=22" % name,) + mut(lambda s: None, logs)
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
