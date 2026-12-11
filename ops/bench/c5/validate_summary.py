"""Validate a C5 hook summary.json (U3.15; 04-lld/03-w3.md §1.3).

Usage: python3 -I ops/bench/c5/validate_summary.py <summary.json>
Exit 0 when every field of ops/bench/c5/README.md "summary.json" is present
with the right type, an entry exists for all five hooks (and both H-TS hosts),
and `pass` follows the pass rule; else print one line per problem and exit 1.
"""

import json
import re
import sys

NUM = "number or null"
INT = "integer or null"
BOOL = "bool"
OBOOL = "bool or null"
STR = "string or null"
LIST = "array of strings"
DICT = "object"

HOOKS = ("cli", "qwen", "ts", "fsync", "wsl")
HOSTS = ("linux", "windows")
RESULTS = ("PASS", "FAIL", "NOT-RUN")
SOURCES = ("live", "fakes")

COMMON = {"result": "result", "reason": "string", "source": "source", "defect": STR}
FIELDS = {
    "cli": {"allow_paid": BOOL, "n_min": INT, "providers": DICT},
    "qwen": {
        "n": INT,
        "errors": INT,
        "p50_s": NUM,
        "p95_s": NUM,
        "p95_max_s": NUM,
        "threads": INT,
        "physical_cores": INT,
        "threads_ok": OBOOL,
        "mlock_ok": OBOOL,
        "warmup_ok": OBOOL,
        "fallback": STR,
    },
    "ts": {"hosts": DICT},
    "fsync": {
        "rounds": INT,
        "rounds_min": INT,
        "acked_total": INT,
        "missing_total": INT,
        "torn_tail_total": INT,
        "armed": INT,
    },
    "wsl": {
        "wsl": OBOOL,
        "memory_gb": NUM,
        "memory_min_gb": NUM,
        "memory_ok": OBOOL,
        "sleep_ac_index": STR,
        "sleep_ok": OBOOL,
    },
}
PROVIDER = {"n": INT, "calls": INT, "ok": INT, "outcomes": DICT, "p50_ms": NUM, "p95_ms": NUM}
TS_HOST = {"host": "string", "rtt_p99_max_ms": NUM, "wal_fsync_p99_max_ms": NUM, "phases": DICT}
TS_PHASE = {"udp": OBOOL, "peers": DICT, "wal_fsync": DICT}
TS_PEER = {
    "n": INT,
    "p50_ms": NUM,
    "p95_ms": NUM,
    "p99_ms": NUM,
    "indicative": BOOL,
    "derp": LIST,
    "direct_port_41641": BOOL,
}
TS_WAL = {"n": INT, "p99_ms": NUM, "indicative": BOOL, "standby_row": BOOL}


def type_ok(value, kind):
    if kind == BOOL:
        return isinstance(value, bool)
    if kind == "string":
        return isinstance(value, str)
    if kind == "result":
        return value in RESULTS
    if kind == "source":
        return value in SOURCES
    if kind == DICT:
        return isinstance(value, dict)
    if kind == LIST:
        return isinstance(value, list) and all(isinstance(v, str) for v in value)
    if value is None:
        return kind != "string"
    if kind == OBOOL:
        return isinstance(value, bool)
    if kind == NUM:
        return isinstance(value, (int, float)) and not isinstance(value, bool)
    if kind == INT:
        return isinstance(value, int) and not isinstance(value, bool)
    return isinstance(value, str)


def fields(block, spec, where, out):
    if not isinstance(block, dict):
        out.append(f"{where} is not an object")
        return False
    for key, kind in spec.items():
        if key not in block:
            out.append(f"{where}.{key} is missing")
        elif not type_ok(block[key], kind):
            out.append(f"{where}.{key} is not a {kind}")
    return True


def counts(block):
    """True when a PASS/FAIL/NOT-RUN entry can count toward pass: true."""
    if block.get("source") != "live":
        return False
    if block.get("result") == "PASS":
        return True
    return block.get("result") == "FAIL" and block.get("defect") is not None


def problems(doc):
    out = []
    if not isinstance(doc, dict):
        return ["top level is not an object"]
    if doc.get("unit") != "U3.15":
        out.append('unit is not "U3.15"')
    if not (isinstance(doc.get("commit"), str) and re.fullmatch(r"[0-9a-f]{40}", doc["commit"])):
        out.append("commit is not 40 lowercase hex")
    if not type_ok(doc.get("image_digests"), LIST):
        out.append("image_digests is not an array of strings")
    defects = doc.get("defects")
    if not type_ok(defects, LIST):
        out.append("defects is not an array of strings")
        defects = []
    if not isinstance(doc.get("pass"), bool):
        out.append("pass is not a bool")
    numbers = doc.get("numbers")
    if not isinstance(numbers, dict):
        return out + ["numbers is not an object"]
    ok_all = True
    for hook in HOOKS:
        block = numbers.get(hook)
        where = f"numbers.{hook}"
        if not fields(block, {**COMMON, **FIELDS[hook]}, where, out):
            ok_all = False
            continue
        if block.get("defect") is not None and block["defect"] not in defects:
            out.append(f"{where}.defect {block['defect']} is not in defects")
        if not counts(block):
            ok_all = False
        if hook == "cli" and isinstance(block.get("providers"), dict):
            for name, p in block["providers"].items():
                fields(p, PROVIDER, f"{where}.providers.{name}", out)
        if hook == "ts" and isinstance(block.get("hosts"), dict):
            for host in HOSTS:
                h = block["hosts"].get(host)
                hw = f"{where}.hosts.{host}"
                if not fields(h, {**COMMON, **TS_HOST}, hw, out):
                    ok_all = False
                    continue
                if not counts(h):
                    ok_all = False
                for phase, ph in (h.get("phases") or {}).items():
                    pw = f"{hw}.phases.{phase}"
                    if not fields(ph, TS_PHASE, pw, out):
                        continue
                    for peer, pe in (ph.get("peers") or {}).items():
                        fields(pe, TS_PEER, f"{pw}.peers.{peer}", out)
                    fields(ph.get("wal_fsync"), TS_WAL, f"{pw}.wal_fsync", out)
    if doc.get("pass") is True and not ok_all:
        out.append("pass is true but a hook is NOT-RUN, from fakes, or FAIL without a defect")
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
