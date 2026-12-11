"""Validate a C1 bench summary.json (U3.11; 04-lld/03-w3.md §1.3).

Usage: python3 -I ops/bench/c1/validate_summary.py <summary.json>
Exit 0 when every field of ops/bench/c1/README.md "summary.json" is present
with the right type, else print one line per problem and exit 1.
"""

import json
import re
import sys

NUM = "number or null"
INT = "integer or null"
BOOL = "bool"
STR = "string or null"

CONFIG1 = {
    "save_p50_ms": NUM,
    "save_p95_ms": NUM,
    "save_p99_ms": NUM,
    "n": INT,
    "indicative": BOOL,
    "upload_ok": BOOL,
    "chunk_kb": INT,
    "commit_wait_p99_ms": NUM,
    "commit_wait_flag": BOOL,
    "fallback": STR,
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
    "recovery_ms": INT,
}


def type_ok(value, kind):
    if kind == BOOL:
        return isinstance(value, bool)
    if value is None:
        return True
    if kind == NUM:
        return isinstance(value, (int, float)) and not isinstance(value, bool)
    if kind == INT:
        return isinstance(value, int) and not isinstance(value, bool)
    return isinstance(value, str)


def problems(doc):
    out = []
    if not isinstance(doc, dict):
        return ["top level is not an object"]
    if doc.get("unit") != "U3.11":
        out.append('unit is not "U3.11"')
    if not (isinstance(doc.get("commit"), str) and re.fullmatch(r"[0-9a-f]{40}", doc["commit"])):
        out.append("commit is not 40 lowercase hex")
    digests = doc.get("image_digests")
    if not (isinstance(digests, list) and all(isinstance(d, str) for d in digests)):
        out.append("image_digests is not an array of strings")
    if doc.get("source") not in ("live", "fakes"):
        out.append('source is not "live" or "fakes"')
    if not isinstance(doc.get("pass"), bool):
        out.append("pass is not a bool")
    elif doc["pass"] and doc.get("source") != "live":
        out.append('pass is true but source is not "live"')
    numbers = doc.get("numbers")
    if not isinstance(numbers, dict):
        return out + ["numbers is not an object"]
    for name, fields in (("config1", CONFIG1), ("config2", CONFIG2)):
        block = numbers.get(name)
        if not isinstance(block, dict):
            out.append(f"numbers.{name} is not an object")
            continue
        for key, kind in fields.items():
            if key not in block:
                out.append(f"numbers.{name}.{key} is missing")
            elif not type_ok(block[key], kind):
                out.append(f"numbers.{name}.{key} is not a {kind}")
    return out


def main(argv):
    if len(argv) != 2:
        print("usage: validate_summary.py <summary.json>")
        return 2
    try:
        with open(argv[1], encoding="utf-8") as f:
            doc = json.load(f)
    except (OSError, ValueError) as e:
        print(f"{argv[1]}: {e}")
        return 1
    found = problems(doc)
    for p in found:
        print(f"{argv[1]}: {p}")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
