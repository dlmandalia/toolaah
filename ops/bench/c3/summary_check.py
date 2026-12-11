"""U3.13 summary.json checks (std only; run with python3 -I).

  python3 -I summary_check.py validate <summary.json>   exit 0 when complete, else 1
  python3 -I summary_check.py get <summary.json> <a.b.c> print one value as JSON
"""

import json
import re
import sys

NUM = "number|null"
BOOL = "bool"

CONFIG1 = {
    "save_p50_ms": NUM,
    "save_p95_ms": NUM,
    "save_p99_ms": NUM,
    "save_n": "int",
    "indicative": BOOL,
    "reallot_visible_p50_ms": NUM,
    "reallot_visible_p95_ms": NUM,
    "reallot_n": "int",
    "reallot_latest_wins": BOOL,
    "busy_count": "int",
    "first_busy_inflight": "int|null",
    "busy_below_limit": BOOL,
    "claim_acquire_max_ms": NUM,
    "claim_acquire_p95_ms": NUM,
    "one_winner_bar": BOOL,
    "one_winner_doc_no": BOOL,
    "claim_lease_checks": "object",
    "not_applicable": "list",
    "rss_peak_mb": NUM,
    "rss_steady_mb": NUM,
    "rss_flag": BOOL,
    "commit_wait_p99_ms": NUM,
    "commit_wait_flag": BOOL,
}

CONFIG2 = {
    "block_3001": BOOL,
    "readyz_503_during_outage": BOOL,
    "no_degrade": BOOL,
    "stay_down": BOOL,
    "flap": BOOL,
    "inflight_3006": BOOL,
    "deadline_3006": BOOL,
    "late_commit_not_done": BOOL,
    "recovery_gated": BOOL,
    "recovery_ms": NUM,
}

LEASE = ("attempt_id_1", "lease_within_1s", "dup_in_progress_no_rerun")


def is_type(v, t):
    for one in t.split("|"):
        if one == "null" and v is None:
            return True
        if one == "bool" and isinstance(v, bool):
            return True
        if one == "int" and isinstance(v, int) and not isinstance(v, bool):
            return True
        if one == "number" and isinstance(v, (int, float)) and not isinstance(v, bool):
            return True
        if one == "object" and isinstance(v, dict):
            return True
        if one == "list" and isinstance(v, list):
            return True
    return False


def problems(s):
    out = []
    if not isinstance(s, dict):
        return ["top level is not an object"]
    if s.get("unit") != "U3.13":
        out.append("unit is not U3.13")
    if not (isinstance(s.get("commit"), str) and re.fullmatch(r"[0-9a-f]{40}", s["commit"])):
        out.append("commit is not 40 hex")
    d = s.get("image_digests")
    if not (isinstance(d, list) and all(isinstance(x, str) for x in d)):
        out.append("image_digests is not a list of strings")
    if s.get("source") not in ("live", "fakes"):
        out.append("source is not live|fakes")
    if not isinstance(s.get("pass"), bool):
        out.append("pass is not a bool")
    elif s.get("source") != "live" and s["pass"]:
        out.append("pass is true but source is not live")
    nums = s.get("numbers")
    if not isinstance(nums, dict):
        return out + ["numbers is not an object"]
    for name, spec in (("config1", CONFIG1), ("config2", CONFIG2)):
        c = nums.get(name)
        if not isinstance(c, dict):
            out.append(f"numbers.{name} is not an object")
            continue
        for k, t in spec.items():
            if k not in c:
                out.append(f"numbers.{name}.{k} missing")
            elif not is_type(c[k], t):
                out.append(f"numbers.{name}.{k} is not {t}")
    c1 = nums.get("config1")
    if isinstance(c1, dict) and isinstance(c1.get("claim_lease_checks"), dict):
        for k in LEASE:
            if not isinstance(c1["claim_lease_checks"].get(k), bool):
                out.append(f"numbers.config1.claim_lease_checks.{k} is not bool")
    if isinstance(c1, dict) and isinstance(c1.get("not_applicable"), list):
        if not all(isinstance(x, str) for x in c1["not_applicable"]):
            out.append("numbers.config1.not_applicable is not a list of strings")
    return out


def main(argv):
    if len(argv) < 3 or argv[1] not in ("validate", "get"):
        print(__doc__.strip(), file=sys.stderr)
        return 2
    try:
        with open(argv[2], encoding="utf-8") as f:
            s = json.load(f)
    except (OSError, ValueError) as e:
        print(f"summary_check: cannot read {argv[2]}: {e}", file=sys.stderr)
        return 1
    if argv[1] == "get":
        v = s
        for part in argv[3].split("."):
            if not isinstance(v, dict) or part not in v:
                print(f"summary_check: no {argv[3]}", file=sys.stderr)
                return 1
            v = v[part]
        print(json.dumps(v))
        return 0
    errs = problems(s)
    for e in errs:
        print(f"summary_check: {e}")
    if not errs:
        print("summary_check: complete")
    return 1 if errs else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
