"""CR-195 pending-delivery bench driver (stdlib only).

Subcommands (see README.md):

  pct <p> [values...]        nearest-rank percentile; prints null for no values
  classify <status> <body>   ok | 3007 | other
  burst  --url U --callers C --n N --out F [--actor A] [--timeout S]
                             N GET /v1/reports/pending-delivery over C callers;
                             one JSON line per request in F
  serial --url U --n N --out F [--actor A] [--timeout S]
                             the same, one request at a time (non-queued)
  summary --in DIR --timeouts K --callers C --commit X --date D --os O
          --project P --out F
                             reads DIR/{seed.json, burst.jsonl, serial_http.jsonl,
                             serial_sql.txt, activity.txt, explain_5yr_all.txt,
                             explain_5yr_party.txt}, writes summary.json; exit 0 pass,
                             1 a verdict failed, 3 an input is missing or unreadable

The request shape is `report()` in tests/e2e/pending_delivery/tests.rs: GET with
`X-Source: ui` and `X-Actor`, no query, no body.
"""

import http.client
import json
import math
import os
import re
import sys
import threading
import time
import urllib.parse

PATH = "/v1/reports/pending-delivery"
ACTOR = "holdout-e2e"
NFR2_MS = 1000.0  # 04-lld/10-delta-v053-budgets.md §1: non-queued p95 <= 1 s
PERMITS = 2  # same §1: M26 semaphore, 2 permits
MIN_SERIAL = 20


class InputError(Exception):
    pass


# ---------------------------------------------------------------- math


def pct(values, p):
    """Nearest rank: the ceil(p/100 * n)-th smallest value (1-based), no interpolation."""
    if not values:
        return None
    xs = sorted(values)
    # p * n is an exact integer product for integer p; divide last to avoid float drift.
    rank = max(1, -(-(int(round(p * 1000)) * len(xs)) // 100000))
    return xs[min(rank, len(xs)) - 1]


def classify(status, body):
    """200 -> ok; 503 whose JSON body has code_num 3007 -> 3007; anything else -> other."""
    if status == 200:
        return "ok"
    if status == 503:
        code = code_num(body)
        if code == 3007:
            return "3007"
    return "other"


def code_num(body):
    try:
        v = json.loads(body) if isinstance(body, str) else json.loads(body.decode("utf-8", "replace"))
    except (ValueError, AttributeError):
        return None
    if isinstance(v, dict) and isinstance(v.get("code_num"), int):
        return v["code_num"]
    return None


def stats(rows):
    """n, p50/p95/p99/max (ms) and the status counts of request rows."""
    ms = [float(r["ms"]) for r in rows]
    counts = {"ok": 0, "3007": 0, "other": 0}
    for r in rows:
        counts[row_class(r)] += 1
    return {
        "n": len(rows),
        "p50_ms": pct(ms, 50),
        "p95_ms": pct(ms, 95),
        "p99_ms": pct(ms, 99),
        "max_ms": max(ms) if ms else None,
        "status_200": counts["ok"],
        "status_503_3007": counts["3007"],
        "status_other": counts["other"],
    }


def row_class(r):
    st = r.get("status")
    if st == 200:
        return "ok"
    if st == 503 and r.get("code_num") == 3007:
        return "3007"
    return "other"


def ms_stats(ms):
    return {
        "n": len(ms),
        "p50_ms": pct(ms, 50),
        "p95_ms": pct(ms, 95),
        "p99_ms": pct(ms, 99),
        "max_ms": max(ms) if ms else None,
    }


# ---------------------------------------------------------------- parsers

TIME_RE = re.compile(r"^Time: ([0-9]+(?:\.[0-9]+)?) ms")
EXEC_RE = re.compile(r"Execution Time: ([0-9]+(?:\.[0-9]+)?) ms")


def parse_sql_times(text):
    """psql \\timing transcript: per `@run i` marker, the sum of the Time: lines after it
    (BEGIN, BEGIN_SQL, STATEMENT_TIMEOUT_SQL, the report statement, COMMIT)."""
    runs = []
    cur = None
    for line in text.splitlines():
        if line.startswith("@run"):
            if cur is not None:
                runs.append(cur)
            cur = 0.0
            continue
        m = TIME_RE.match(line.strip())
        if m and cur is not None:
            cur += float(m.group(1))
    if cur is not None:
        runs.append(cur)
    return [round(x, 3) for x in runs]


def parse_activity(text):
    """`@act|<epoch>|<count>` sample lines -> list of counts."""
    out = []
    for line in text.splitlines():
        parts = line.strip().split("|")
        if len(parts) == 3 and parts[0] == "@act":
            try:
                out.append(int(parts[2]))
            except ValueError:
                pass
    return out


def parse_explain_ms(text):
    m = EXEC_RE.search(text)
    return float(m.group(1)) if m else None


def parse_current_user(text):
    lines = [l.strip() for l in text.splitlines()]
    for i, l in enumerate(lines):
        if l == "current_user" and i + 2 < len(lines):
            return lines[i + 2]
    return None


def read(path):
    try:
        with open(path, encoding="utf-8") as f:
            return f.read()
    except OSError as e:
        raise InputError(f"cannot read {path}: {e}")


def read_jsonl(path):
    rows = []
    for i, line in enumerate(read(path).splitlines(), 1):
        if not line.strip():
            continue
        try:
            rows.append(json.loads(line))
        except ValueError as e:
            raise InputError(f"{path}:{i}: {e}")
    return rows


# ---------------------------------------------------------------- HTTP


def one_request(url, actor, timeout):
    u = urllib.parse.urlsplit(url)
    t0 = time.time()
    p0 = time.perf_counter()
    status, code = 0, None
    err = None
    try:
        conn = http.client.HTTPConnection(u.hostname, u.port or 80, timeout=timeout)
        conn.request("GET", PATH, headers={"X-Source": "ui", "X-Actor": actor})
        resp = conn.getresponse()
        body = resp.read()
        status = resp.status
        code = code_num(body) if status != 200 else None
        conn.close()
    except (OSError, http.client.HTTPException) as e:
        err = f"{type(e).__name__}: {e}"
    ms = (time.perf_counter() - p0) * 1000.0
    row = {"t_start": round(t0, 6), "ms": round(ms, 3), "status": status, "code_num": code}
    if err:
        row["error"] = err
    return row


def run_requests(url, callers, n, actor, timeout):
    rows = []
    lock = threading.Lock()
    nxt = [0]
    barrier = threading.Barrier(callers)

    def caller(cid):
        barrier.wait()
        while True:
            with lock:
                i = nxt[0]
                if i >= n:
                    return
                nxt[0] += 1
            r = one_request(url, actor, timeout)
            r["i"] = i
            r["caller"] = cid
            with lock:
                rows.append(r)

    ts = [threading.Thread(target=caller, args=(c,)) for c in range(callers)]
    for t in ts:
        t.start()
    for t in ts:
        t.join()
    rows.sort(key=lambda r: r["i"])
    return rows


def write_rows(path, rows):
    with open(path, "w", encoding="utf-8") as f:
        for r in rows:
            f.write(json.dumps(r) + "\n")


def fmt(v):
    return "null" if v is None else (f"{v:.3f}" if isinstance(v, float) else str(v))


def line(name, s):
    keys = ["n", "p50_ms", "p95_ms", "p99_ms", "max_ms", "status_200", "status_503_3007", "status_other"]
    return name + " " + " ".join(f"{k}={fmt(s[k])}" for k in keys if k in s)


# ---------------------------------------------------------------- summary


def summary(a):
    d = a["in"]
    try:
        seed = json.loads(read(os.path.join(d, "seed.json")))
    except ValueError as e:
        raise InputError(f"seed.json: {e}")
    burst = read_jsonl(os.path.join(d, "burst.jsonl"))
    serial = read_jsonl(os.path.join(d, "serial_http.jsonl"))
    sql_ms = parse_sql_times(read(os.path.join(d, "serial_sql.txt")))
    act = parse_activity(read(os.path.join(d, "activity.txt")))
    ex_all_txt = read(os.path.join(d, "explain_5yr_all.txt"))
    ex_party_txt = read(os.path.join(d, "explain_5yr_party.txt"))
    for r in burst + serial:
        if "ms" not in r or "status" not in r:
            raise InputError(f"request row without ms/status: {r}")

    ex = {
        "all_ms": parse_explain_ms(ex_all_txt),
        "party_ms": parse_explain_ms(ex_party_txt),
        "all_current_user": parse_current_user(ex_all_txt),
        "party_current_user": parse_current_user(ex_party_txt),
    }
    b = stats(burst)
    b["callers"] = int(a["callers"])
    sh = stats(serial)
    sq = ms_stats(sql_ms)
    sem = {
        "permits": PERMITS,
        "samples": len(act),
        "sample_interval_ms": 50,
        "max_concurrent_report_statements": max(act) if act else None,
    }

    v = {
        "explain_within_nfr2": all(x is not None and x <= NFR2_MS for x in (ex["all_ms"], ex["party_ms"])),
        "serial_p95_within_nfr2": (
            sh["n"] >= MIN_SERIAL
            and sh["status_200"] == sh["n"]
            and sh["p95_ms"] is not None
            and sh["p95_ms"] <= NFR2_MS
            and sq["n"] >= MIN_SERIAL
            and sq["p95_ms"] is not None
            and sq["p95_ms"] <= NFR2_MS
        ),
        "semaphore_ok": bool(act) and max(act) <= PERMITS,
        "burst_no_unexpected_status": b["n"] > 0 and b["status_other"] == 0,
    }
    out = {
        "unit": "CR-195",
        "project": a["project"],
        "commit": a["commit"],
        "date": a["date"],
        "os": a["os"],
        "nfr2_ms": NFR2_MS,
        "seed": seed,
        "explain": ex,
        "burst": b,
        "serial_all_http": sh,
        "serial_party_sql": sq,
        "semaphore": sem,
        "pending_delivery_timeout_events": int(a["timeouts"]),
        "verdicts": v,
        "pass": all(v.values()),
    }
    tmp = a["out"] + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=2)
        f.write("\n")
    os.replace(tmp, a["out"])

    print(f"seed trades={seed.get('trades')} parties={seed.get('parties')} delivered={seed.get('delivered')} "
          f"part_delivered={seed.get('part_delivered')} pending={seed.get('pending')} "
          f"no_date={seed.get('no_date')} range={seed.get('date_from')}..{seed.get('date_to')}")
    print(f"explain all_ms={fmt(ex['all_ms'])} party_ms={fmt(ex['party_ms'])} "
          f"current_user={ex['all_current_user']}/{ex['party_current_user']}")
    print(line(f"burst callers={b['callers']}", b))
    print(line("serial_all_http", sh))
    print(line("serial_party_sql", sq))
    print(f"semaphore samples={sem['samples']} max_concurrent_report_statements="
          f"{fmt(sem['max_concurrent_report_statements'])} permits={PERMITS}")
    print(f"pending_delivery_timeout_events={out['pending_delivery_timeout_events']}")
    for k, val in v.items():
        print(f"{'PASS' if val else 'FAIL'} {k}")
    print(f"pass={'true' if out['pass'] else 'false'}")
    return 0 if out["pass"] else 1


def opts(argv, names):
    a = {}
    i = 0
    while i < len(argv):
        k = argv[i]
        if not k.startswith("--") or k[2:] not in names or i + 1 >= len(argv):
            raise SystemExit(f"pd.py: bad argument {k!r}")
        a[k[2:]] = argv[i + 1]
        i += 2
    missing = [n for n in names if n not in a and names[n] is None]
    if missing:
        raise SystemExit(f"pd.py: missing --{missing[0]}")
    return {n: a.get(n, names[n]) for n in names}


def main(argv):
    if not argv:
        print(__doc__, file=sys.stderr)
        return 2
    cmd, rest = argv[0], argv[1:]
    if cmd == "pct":
        vals = [float(x) for x in rest[1:]]
        r = pct(vals, float(rest[0]))
        print("null" if r is None else (int(r) if r == int(r) and "." not in " ".join(rest[1:]) else r))
        return 0
    if cmd == "classify":
        print(classify(int(rest[0]), rest[1] if len(rest) > 1 else ""))
        return 0
    if cmd in ("burst", "serial"):
        a = opts(rest, {"url": None, "n": None, "out": None, "callers": "1", "actor": ACTOR, "timeout": "10"})
        callers = int(a["callers"]) if cmd == "burst" else 1
        rows = run_requests(a["url"], callers, int(a["n"]), a["actor"], float(a["timeout"]))
        write_rows(a["out"], rows)
        print(line(f"{cmd} callers={callers}", stats(rows)))
        return 0
    if cmd == "summary":
        a = opts(rest, {"in": None, "timeouts": None, "callers": None, "commit": None, "date": None,
                        "os": None, "project": None, "out": None})
        try:
            return summary(a)
        except InputError as e:
            print(f"pd.py summary: {e}", file=sys.stderr)
            return 3
    print(f"pd.py: unknown subcommand {cmd}", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
