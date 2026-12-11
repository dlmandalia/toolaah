#!/usr/bin/env python3
"""U3.24 settle bench gate (04-lld/05-delta-v027-budgets.md §4, 00-bench-hooks.md §2).

Usage: latency_gate.py <dir>

Reads <dir>/settle.csv, burst.csv and outage.txt written by the M38 settle bench, writes
<dir>/gate.txt and prints the same report. Percentiles are nearest-rank (index = ceil(q*n),
1-based); a p99 with n < 1,000 is labelled "indicative" and still gates.
Exit 0: every gate passes. 1: a gate fails. 2: usage error, or a missing or unreadable input.
"""
import csv
import sys
from pathlib import Path

# Budgets §1-2 / §4 limits (ms).
UNDER_HEAD_LIMIT_MS = 5
UNDER_HEAD_RTS = 2
HEAD_HOLD_LIMIT_MS = 60
TXN_LIMIT_MS = 150
SERIES_HOLD_LIMIT_MS = 75
UI_SAVE_LIMIT_MS = 500
# 00-bench-hooks §2: >= 10 interleaved reps; p99 needs n >= 1,000 or it is indicative.
MIN_REPS = 10
P99_MIN_N = 1000

GATED = [
    ("under_head_ms", UNDER_HEAD_LIMIT_MS),
    ("head_hold_ms", HEAD_HOLD_LIMIT_MS),
    ("txn_ms", TXN_LIMIT_MS),
    ("series_hold_ms", SERIES_HOLD_LIMIT_MS),
]


class InputError(Exception):
    """A missing or unreadable input file (exit 2)."""


def nearest_rank(values, pct):
    """Nearest-rank percentile of `values`, `pct` in whole percent."""
    ordered = sorted(values)
    rank = max(1, -(-pct * len(ordered) // 100))
    return ordered[rank - 1]


def read_csv(path, columns):
    try:
        with open(path, newline="", encoding="utf-8") as f:
            reader = csv.DictReader(f)
            missing = [c for c in columns if c not in (reader.fieldnames or [])]
            if missing:
                raise InputError(f"{path}: missing columns {', '.join(missing)}")
            return list(reader)
    except OSError as e:
        raise InputError(f"{path}: {e.strerror or e}") from e


def number(path, row, column):
    try:
        return float(row[column])
    except (TypeError, ValueError) as e:
        raise InputError(f"{path}: {column} is not a number: {row[column]!r}") from e


def stats_line(label, values):
    n = len(values)
    p99 = f"{nearest_rank(values, 99):.3f}"
    if n < P99_MIN_N:
        p99 += " (indicative)"
    return (
        f"  {label}: n={n} p50={nearest_rank(values, 50):.3f} "
        f"p95={nearest_rank(values, 95):.3f} p99={p99}"
    )


def gate_line(ok, text):
    return f"{'PASS' if ok else 'FAIL'} {text}"


def p99_gate(name, scope, values, limit):
    p99 = nearest_rank(values, 99)
    label = " indicative" if len(values) < P99_MIN_N else ""
    return gate_line(
        p99 <= limit, f"{name} {scope} p99{label} {p99:.3f} <= {limit} (n={len(values)})"
    )


def evaluate(directory):
    """Returns (report lines, all passed)."""
    d = Path(directory)
    settle_path, burst_path, outage_path = d / "settle.csv", d / "burst.csv", d / "outage.txt"
    settle = read_csv(settle_path, ["rep", "config", "under_head_rts"] + [g[0] for g in GATED])
    burst = read_csv(burst_path, ["rep", "kind", "ms"])
    try:
        outage = [ln.strip() for ln in outage_path.read_text(encoding="utf-8").splitlines()]
    except OSError as e:
        raise InputError(f"{outage_path}: {e.strerror or e}") from e
    outage = [ln for ln in outage if ln]

    configs = sorted({r["config"] for r in settle})
    lines = [f"U3.24 settle latency gate: {d}", "", "stats (ms, nearest-rank):"]
    gates = []
    for field, limit in GATED:
        lines.append(f"{field}:")
        scopes = [(c, [r for r in settle if r["config"] == c]) for c in configs]
        scopes.append(("all", settle))
        for scope, rows in scopes:
            values = [number(settle_path, r, field) for r in rows]
            if not values:
                continue
            lines.append(stats_line(scope, values))
            gates.append(p99_gate(field, scope, values, limit))

    rts_bad = [r for r in settle if r["under_head_rts"].strip() != str(UNDER_HEAD_RTS)]
    gates.append(
        gate_line(
            bool(settle) and not rts_bad,
            f"under_head_rts == {UNDER_HEAD_RTS} on every row ({len(rts_bad)} of {len(settle)} differ)",
        )
    )
    rev32 = sum(1 for r in settle if r["config"] == "rev32")
    gates.append(gate_line(rev32 > 0, f"rev32 (32-reversal worst case) present n={rev32}"))

    saves = [number(burst_path, r, "ms") for r in burst if r["kind"] == "ui_save"]
    lines.append("ui_save (F17 burst):")
    if saves:
        lines.append(stats_line("burst", saves))
        gates.append(p99_gate("ui_save", "burst", saves, UI_SAVE_LIMIT_MS))
    else:
        gates.append(gate_line(False, "ui_save burst: no rows"))
    for kind in ("reallot", "settle"):
        values = [number(burst_path, r, "ms") for r in burst if r["kind"] == kind]
        if values:
            lines.append(stats_line(kind, values))

    reps = len({r["rep"] for r in settle})
    gates.append(gate_line(reps >= MIN_REPS, f"reps {reps} >= {MIN_REPS}"))
    if not outage:
        gates.append(gate_line(False, "outage: no lines"))
    for ln in outage:
        gates.append(gate_line(ln.startswith("PASS"), f"outage: {ln}"))

    passed = all(g.startswith("PASS") for g in gates)
    lines += ["", "gates:"] + gates
    lines += ["", f"RESULT: {'PASS' if passed else 'FAIL'}"]
    return lines, passed


def main(argv):
    if len(argv) != 2:
        print("usage: latency_gate.py <dir>", file=sys.stderr)
        return 2
    try:
        lines, passed = evaluate(argv[1])
    except InputError as e:
        print(f"latency_gate: {e}", file=sys.stderr)
        return 2
    report = "\n".join(lines) + "\n"
    try:
        (Path(argv[1]) / "gate.txt").write_text(report, encoding="utf-8")
    except OSError as e:
        print(f"latency_gate: cannot write gate.txt: {e}", file=sys.stderr)
        return 2
    sys.stdout.write(report)
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
