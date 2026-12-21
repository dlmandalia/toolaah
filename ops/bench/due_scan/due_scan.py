#!/usr/bin/env python3
"""CR-193 M12 due-scan bench helper (G7 M-3). Driven by ops/bench/due_scan/run.sh.

Usage:
  due_scan.py sql                                   print the three extracted queries as JSON
  due_scan.py dataset <container>                   write the dataset counts and the party pick (JSON)
  due_scan.py measure <container> <phase> <dir> <dataset.json>
                                                    bench the three queries as toolaah_app, write
                                                    <dir>/phase-<phase>.json, append to explain.txt
  due_scan.py summary <dir> <dataset.json> <index_0227 0|1> <phase>...
                                                    write <dir>/summary.json; exit 0 final_pass,
                                                    1 budget missed, 3 a result check failed

The SQL comes from the Rust constants at run time (Rust's backslash-newline rule applied), never from
a copy. Percentiles are nearest-rank (index = ceil(q*n), 1-based) as in ops/bench/settle/latency_gate.py.
"""
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
BENCH_TODAY = "2026-12-21"
SEED = "setseed(0.193)"
BUDGET_P99_MS = 50
WARMUP = 10
N_TIMED = 200
MIN_DUE_FOR_PARTY = 20

# (constant, source file, parameter types)
QUERIES = [
    ("DUE_SELL_TRADES", "crates/toolaah-alloc/src/pg/future_gate.rs", ["text"]),
    ("CANDIDATES", "crates/toolaah-alloc/src/pg/commit.rs", ["bigint", "text"]),
    ("NOT_DUE_UNTIL", "crates/toolaah-alloc/src/pg/commit.rs", ["bigint", "text"]),
]

# The due predicate of DUE_SELL_TRADES and CANDIDATES, used only for the dataset counts.
DUE_OPEN_SELL = (
    "t.side = 'sell' AND NOT t.void AND v.pending > 0 "
    "AND v.status IN ('OPEN', 'PART_DELIVERED') AND t.promised_date {op} date '" + BENCH_TODAY + "'"
)


class ExtractError(Exception):
    """A missing or unparsable Rust `&str` constant."""


def extract_const(source, name):
    """Text of the Rust `const <name>: &str = "...";` in `source`, with escapes applied."""
    m = re.search(r"\bconst\s+" + re.escape(name) + r"\s*:\s*&(?:'static\s+)?str\s*=\s*\"", source)
    if not m:
        raise ExtractError(f"constant {name} not found")
    out = []
    i = m.end()
    simple = {"n": "\n", "t": "\t", "r": "\r", "0": "\0", "\\": "\\", '"': '"', "'": "'"}
    while i < len(source):
        c = source[i]
        if c == '"':
            if not re.match(r"\s*;", source[i + 1:]):
                raise ExtractError(f"constant {name}: literal is not followed by ';'")
            return "".join(out)
        if c == "\\":
            nxt = source[i + 1:i + 2]
            if nxt == "\n" or source[i + 1:i + 3] == "\r\n":
                # Rust drops the newline and the next line's leading whitespace.
                i += 2 if nxt == "\n" else 3
                while i < len(source) and source[i] in " \t\r\n":
                    i += 1
                continue
            if nxt in simple:
                out.append(simple[nxt])
                i += 2
                continue
            raise ExtractError(f"constant {name}: unsupported escape \\{nxt}")
        out.append(c)
        i += 1
    raise ExtractError(f"constant {name}: unterminated literal")


def queries():
    """[(constant, source file, param types, sql)] read from the crates."""
    found = []
    for name, rel, types in QUERIES:
        path = ROOT / rel
        sql = extract_const(path.read_text(encoding="utf-8"), name)
        if "$1" not in sql:
            raise ExtractError(f"constant {name}: no $1 placeholder")
        found.append((name, rel, types, sql))
    return found


def nearest_rank(values, pct):
    """Nearest-rank percentile of `values`, `pct` in whole percent."""
    ordered = sorted(values)
    rank = max(1, -(-pct * len(ordered) // 100))
    return ordered[rank - 1]


def psql(container, user, script):
    """Runs `script` in one psql session in `container`; returns stdout."""
    cmd = ["docker", "exec", "-i", container, "psql", "-X", "-q", "-v", "ON_ERROR_STOP=1",
           "-U", user, "-d", "postgres", "-f", "-"]
    r = subprocess.run(cmd, input=script, capture_output=True, text=True)
    if r.returncode != 0:
        raise RuntimeError(f"psql as {user} failed ({r.returncode}): {r.stderr.strip()}")
    return r.stdout


def scalar_rows(container, sql):
    out = psql(container, "postgres", "\\pset format unaligned\n\\pset tuples_only on\n" + sql + ";\n")
    return [ln for ln in out.splitlines() if ln]


def dataset(container):
    """Dataset counts plus the benched party: the counterparty with the most trade rows."""
    due = DUE_OPEN_SELL.format(op="<=")
    future = DUE_OPEN_SELL.format(op=">")
    row = scalar_rows(container, f"""SELECT json_build_object(
        'total_trades', count(*),
        'buy', count(*) FILTER (WHERE t.side = 'buy'),
        'sell', count(*) FILTER (WHERE t.side = 'sell'),
        'void', count(*) FILTER (WHERE t.void),
        'hold', count(*) FILTER (WHERE t.promised_date IS NULL),
        'delivered', count(*) FILTER (WHERE v.status = 'DELIVERED' AND NOT v.closed_short),
        'short_closed', count(*) FILTER (WHERE v.closed_short),
        'open_or_part_delivered', count(*) FILTER (WHERE NOT t.void
            AND v.status IN ('OPEN', 'PART_DELIVERED')),
        'due_open_sell', count(*) FILTER (WHERE {due}),
        'min_trade_day', to_char(min(t.trade_day), 'YYYY-MM-DD'),
        'max_trade_day', to_char(max(t.trade_day), 'YYYY-MM-DD'),
        'parties', count(DISTINCT t.counterparty_id),
        'commodities', count(DISTINCT t.commodity_id),
        'allocation_rows', (SELECT count(*) FROM allocation),
        'bar_rows', (SELECT count(*) FROM bar),
        'receipt_rows', (SELECT count(*) FROM receipt))
        FROM trade t JOIN trade_delivery_v v ON v.trade_id = t.id""")
    data = json.loads(row[0])
    party = scalar_rows(container, f"""SELECT json_build_object('id', t.counterparty_id,
        'trades', count(*), 'due_open_sell', count(*) FILTER (WHERE {due}),
        'future_open_sell', count(*) FILTER (WHERE {future}))
        FROM trade t JOIN trade_delivery_v v ON v.trade_id = t.id
        GROUP BY t.counterparty_id ORDER BY count(*) DESC, t.counterparty_id LIMIT 1""")
    data["party"] = json.loads(party[0])
    data["pg_version"] = scalar_rows(container, "SHOW server_version")[0]
    return data


def check_dataset(data):
    """Problems with the seeded data against the spec's shape (empty when fine)."""
    bad = []
    if data["total_trades"] < 50000:
        bad.append(f"total_trades {data['total_trades']} < 50000")
    if not 200 <= data["due_open_sell"] <= 500:
        bad.append(f"due_open_sell {data['due_open_sell']} not in 200..500")
    for key in ("void", "hold", "delivered", "short_closed", "open_or_part_delivered"):
        if data[key] == 0:
            bad.append(f"{key} is 0")
    party = data["party"]
    if party["due_open_sell"] < MIN_DUE_FOR_PARTY:
        bad.append(f"party {party['id']} has {party['due_open_sell']} due open sells < {MIN_DUE_FOR_PARTY}")
    if party["future_open_sell"] < 1:
        bad.append(f"party {party['id']} has no open sell due after {BENCH_TODAY}")
    return bad


def sql_literal(value):
    return str(value) if isinstance(value, int) else "'" + str(value).replace("'", "''") + "'"


def params_for(name, party_id):
    return [BENCH_TODAY] if name == "DUE_SELL_TRADES" else [party_id, BENCH_TODAY]


def bench_script(types, sql, params):
    args = ", ".join(sql_literal(p) for p in params)
    execute = f"EXECUTE q({args});\n"
    return (
        f"PREPARE q({', '.join(types)}) AS {sql};\n"
        "\\o /dev/null\n" + execute * WARMUP + "\\o\n"
        "\\echo @@EXPLAIN\n"
        f"EXPLAIN (ANALYZE, BUFFERS) EXECUTE q({args});\n"
        "\\echo @@ROWS\n"
        "\\pset format unaligned\n\\pset tuples_only on\n" + execute + "\\pset tuples_only off\n"
        "\\pset format aligned\n"
        "\\echo @@TIMED\n"
        "\\o /dev/null\n\\timing on\n" + execute * N_TIMED + "\\timing off\n\\o\n"
        "\\echo @@END\n"
    )


def section(out, start, end):
    return out.split(f"@@{start}\n", 1)[1].split(f"@@{end}\n", 1)[0]


def timings(text):
    return [float(m) for m in re.findall(r"^Time: ([0-9.]+) ms", text, re.M)]


def measure_one(container, name, rel, types, sql, params):
    out = psql(container, "toolaah_app", bench_script(types, sql, params))
    plan = section(out, "EXPLAIN", "ROWS")
    rows = [ln for ln in section(out, "ROWS", "TIMED").splitlines() if ln]
    times = timings(section(out, "TIMED", "END"))
    if len(times) != N_TIMED:
        raise RuntimeError(f"{name}: {len(times)} timings, expected {N_TIMED}")
    if name == "NOT_DUE_UNTIL":
        ok = len(rows) == 1 and re.fullmatch(r"\d{4}-\d{2}-\d{2}", rows[0]) is not None
        result = rows[0] if rows else None
    else:
        ok = len(rows) > 0
        result = None
    entry = {
        "source_file": rel,
        "constant": name,
        "sql": sql,
        "params": params,
        "n": len(times),
        "rows": len(rows),
        "p50_ms": nearest_rank(times, 50),
        "p95_ms": nearest_rank(times, 95),
        "p99_ms": nearest_rank(times, 99),
        "max_ms": max(times),
        "seq_scan_on_trade": re.search(r"Seq Scan on trade\b", plan) is not None,
        "result_ok": ok,
    }
    if result is not None:
        entry["value"] = result
    return entry, plan


def measure(container, phase, out_dir, data):
    out_dir = Path(out_dir)
    version = scalar_rows(container, "SHOW server_version")[0]
    party = data["party"]["id"]
    entries = {}
    with open(out_dir / "explain.txt", "a", encoding="utf-8") as f:
        for name, rel, types, sql in queries():
            params = params_for(name, party)
            entry, plan = measure_one(container, name, rel, types, sql, params)
            entries[name] = entry
            f.write(f"===== phase: {phase} | query: {name} | constant: {rel}::{name} | "
                    f"params: {json.dumps(params)} | server_version: {version} =====\n")
            f.write(f"-- {sql}\n")
            f.write(plan.rstrip("\n") + "\n\n")
            print(f"[{phase}] {name} ({rel}) params={json.dumps(params)} rows={entry['rows']}"
                  f"{' value=' + entry['value'] if 'value' in entry else ''} n={entry['n']} "
                  f"p50={entry['p50_ms']:.3f} p95={entry['p95_ms']:.3f} p99={entry['p99_ms']:.3f} "
                  f"max={entry['max_ms']:.3f} ms seq_scan_on_trade={entry['seq_scan_on_trade']} "
                  f"result_ok={entry['result_ok']}")
            print(f"[{phase}] {name} sql: {sql}")
    phase_doc = {"name": phase, "queries": entries}
    (out_dir / f"phase-{phase}.json").write_text(json.dumps(phase_doc, indent=2) + "\n", encoding="utf-8")
    return phase_doc


def build_summary(pg_version, data, index_0227, phases):
    """summary.json document. budget_met: every final p99 <= budget. results_ok: every query of every
    phase has n >= N_TIMED and passed its result check. final_pass needs both."""
    final = phases[-1]["queries"] if phases else {}
    complete = bool(final) and all(len(p["queries"]) == len(QUERIES) for p in phases)
    budget_met = complete and all(q["p99_ms"] <= BUDGET_P99_MS for q in final.values())
    results_ok = complete and all(
        q["n"] >= N_TIMED and q.get("result_ok", True) for p in phases for q in p["queries"].values()
    )
    return {
        "pg_version": pg_version,
        "bench_today": BENCH_TODAY,
        "seed": SEED,
        "dataset": data,
        "index_0227": index_0227,
        "budget_p99_ms": BUDGET_P99_MS,
        "phases": phases,
        "budget_met": budget_met,
        "results_ok": results_ok,
        "final_pass": budget_met and results_ok,
    }


def main(argv):
    cmd = argv[1] if len(argv) > 1 else ""
    if cmd == "sql" and len(argv) == 2:
        print(json.dumps([{"constant": n, "source_file": r, "param_types": t, "sql": s}
                          for n, r, t, s in queries()], indent=2))
        return 0
    if cmd == "dataset" and len(argv) == 3:
        data = dataset(argv[2])
        print(json.dumps(data))
        bad = check_dataset(data)
        for b in bad:
            print(f"dataset check FAILED: {b}", file=sys.stderr)
        return 2 if bad else 0
    if cmd == "measure" and len(argv) == 6:
        data = json.loads(Path(argv[5]).read_text(encoding="utf-8"))
        measure(argv[2], argv[3], argv[4], data)
        return 0
    if cmd == "summary" and len(argv) >= 6:
        out_dir = Path(argv[2])
        data = json.loads(Path(argv[3]).read_text(encoding="utf-8"))
        phases = [json.loads((out_dir / f"phase-{p}.json").read_text(encoding="utf-8"))
                  for p in argv[5:]]
        pg_version = data.pop("pg_version")
        doc = build_summary(pg_version, data, argv[4] == "1", phases)
        (out_dir / "summary.json").write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
        for p in phases:
            for name, q in p["queries"].items():
                verdict = "PASS" if q["p99_ms"] <= BUDGET_P99_MS else "FAIL"
                print(f"{verdict} [{p['name']}] {name} p99 {q['p99_ms']:.3f} <= {BUDGET_P99_MS} ms "
                      f"(n={q['n']})")
        print(f"RESULT: {'PASS' if doc['final_pass'] else 'FAIL'} (final phase {phases[-1]['name']}, "
              f"budget_met={doc['budget_met']}, results_ok={doc['results_ok']})")
        if not doc["results_ok"]:
            return 3
        return 0 if doc["budget_met"] else 1
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv))
    except (ExtractError, RuntimeError, OSError) as e:
        print(f"due_scan: {e}", file=sys.stderr)
        sys.exit(2)
