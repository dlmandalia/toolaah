"""U3_14_evidence_summary_json_complete: check a C4 summary.json (03-w3 §1.3, spec req 10).

Usage: python3 -I ops/bench/c4/validate_summary.py <summary.json>
Prints "ok <file>" and exits 0, or "invalid <file>: <reason>" and exits 1.
"""

import json
import re
import sys

GATES = ("permits", "fail_fast", "reply_60s", "holding_45s", "claim_lease", "rss")


def is_int(v):
    return type(v) is int


def is_num(v):
    return type(v) in (int, float)


def opt(check):
    return lambda v: v is None or check(v)


def is_str(v):
    return type(v) is str


def is_bool(v):
    return type(v) is bool


STEP = {"provider": is_str, "outcome": is_str, "ms": is_int, "queue_ms": is_int}
MESSAGE = {
    "msg_id": is_str,
    "case": lambda v: v in ("burst", "slow"),
    "provider": opt(is_str),
    "steps": lambda v: type(v) is list,
    "queue_ms_total": is_int,
    "reply_ms": opt(is_int),
    "final_replies": is_int,
    "holding_sent": is_int,
    "holding_ms": opt(is_int),
    "claim_state": opt(is_str),
    "attempt_id": opt(is_int),
}
NUMBERS = {
    "t0_spread_ms": opt(is_int),
    "messages": lambda v: type(v) is list,
    "peak_cloud": is_int,
    "peak_local": is_int,
    "permits_verifiable": is_bool,
    "busy_count": is_int,
    "busy_exercised": is_bool,
    "holding_exercised": is_bool,
    "rss_peak_mb": opt(is_num),
    "rss_flag": is_bool,
    "gates": lambda v: type(v) is dict,
}


def fields(obj, spec, where):
    if type(obj) is not dict:
        return "%s is not an object" % where
    for key, check in spec.items():
        if key not in obj:
            return "missing %s.%s" % (where, key)
        if not check(obj[key]):
            return "bad type or value for %s.%s: %r" % (where, key, obj[key])
    return None


def validate(s):
    top = {
        "unit": lambda v: v == "U3.14",
        "commit": lambda v: is_str(v) and re.fullmatch(r"[0-9a-f]{40}", v) is not None,
        "image_digests": lambda v: type(v) is list and all(is_str(d) for d in v),
        "source": lambda v: v in ("live", "fakes"),
        "pass": is_bool,
        "numbers": lambda v: type(v) is dict,
    }
    err = fields(s, top, "summary") or fields(s["numbers"], NUMBERS, "numbers")
    if err:
        return err
    n = s["numbers"]
    err = fields(n["gates"], {g: is_bool for g in GATES}, "numbers.gates")
    if err:
        return err
    if len(n["messages"]) < 5:
        return "numbers.messages has %d entries, need 5 or more" % len(n["messages"])
    for i, m in enumerate(n["messages"]):
        err = fields(m, MESSAGE, "numbers.messages[%d]" % i)
        if err:
            return err
        for j, st in enumerate(m["steps"]):
            err = fields(st, STEP, "numbers.messages[%d].steps[%d]" % (i, j))
            if err:
                return err
    if s["source"] == "fakes" and s["pass"]:
        return "pass is true on a fakes-sourced summary"
    if s["pass"] and not all(n["gates"].values()):
        return "pass is true with a failed gate"
    return None


def main():
    path = sys.argv[1]
    try:
        with open(path, encoding="utf-8") as f:
            s = json.load(f)
    except (OSError, ValueError) as e:
        print("invalid %s: %s" % (path, e))
        return 1
    err = validate(s)
    if err:
        print("invalid %s: %s" % (path, err))
        return 1
    print("ok %s" % path)
    return 0


sys.exit(main())
