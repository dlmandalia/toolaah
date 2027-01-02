#!/usr/bin/env python3
"""CR-223: line up the per-sample stamps of a diag run (diag.patch applied) with the setup, body
and teardown windows of the other tests in the same m21_handoff_bench process.

Run: python3 -I evidence/CR-223/analyze.py evidence/CR-223/logs/diag-ci-*.log

Each timed sample (CR223-SAMPLE <bench> <i> <ms> <wall stop>) is put in the first class that
matches, at its stop stamp, among the windows of the *other* tests (CR223-PHASE lines):
  drop     another test is inside DROP DATABASE ... WITH (FORCE)
  setup    another test is inside CREATE DATABASE + applying contracts/sql/*.sql
  lock_ord a lock_order test body is running (between its migrations-done and drop-start)
  bench    only other bench bodies are running
  alone    no other test of the binary is running
Prints n, p50, p99 (nearest rank), max and the count over the bench's cap per class.
"""
import re
import sys

CAPS = {"t5_t6": 50, "t6_release": 55, "gate_close_20": 100}
TEST = {"t5_t6": "t5_t6", "t6_release": "t6_release", "gate_close_20": "gate_close_20"}


def secs(t):
    h, m, s = t.split(":")
    return int(h) * 3600 + int(m) * 60 + float(s)


def pct(v, p):
    v = sorted(v)
    if not v:
        return 0.0
    r = max(-(-p * len(v) // 100), 1)
    return v[r - 1]


def windows(lines):
    """test -> {phase: seconds}; a db name toolaah_cr194_<pid>_<test>_<n> maps back to <test>."""
    w = {}
    for l in lines:
        m = re.search(r"CR223-PHASE (\S+) (\S+) ([0-9:.]+)$", l)
        if not m:
            continue
        who, phase, at = m.groups()
        d = re.match(r"toolaah_cr194_\d+_(.+)_\d+$", who)
        who = d.group(1) if d else who
        w.setdefault(who, {})[phase] = secs(at)
    return w


def classify(bench, at, w):
    inside = lambda t, a, b: a in w[t] and b in w[t] and w[t][a] <= at <= w[t][b]
    others = [t for t in w if t != bench]
    if any(inside(t, "drop-start", "drop-done") for t in others):
        return "drop"
    if any(inside(t, "create-start", "migrations-done") for t in others):
        return "setup"
    if any(inside(t, "migrations-done", "drop-start") for t in others if t.startswith("lo_")):
        return "lock_ord"
    if any(inside(t, "migrations-done", "drop-start") for t in others):
        return "bench"
    return "alone"


def main(paths):
    agg = {}
    for p in paths:
        lines = open(p).read().splitlines()
        w = windows(lines)
        for l in lines:
            m = re.search(r"CR223-SAMPLE (\S+) (\d+) ([0-9.]+) ([0-9:.]+)$", l)
            if m:
                bench, _, ms, at = m.groups()
                c = classify(bench, secs(at), w)
                agg.setdefault(bench, {}).setdefault(c, []).append(float(ms))
    order = ["drop", "setup", "lock_ord", "bench", "alone"]
    print(f"files: {len(paths)}")
    print("bench\tclass\tn\tp50_ms\tp99_ms\tmax_ms\tover_cap")
    for bench in CAPS:
        for c in order:
            v = agg.get(bench, {}).get(c, [])
            if v:
                over = sum(x > CAPS[bench] for x in v)
                print(f"{bench}\t{c}\t{len(v)}\t{pct(v, 50):.2f}\t{pct(v, 99):.2f}\t{max(v):.2f}\t{over}")


if __name__ == "__main__":
    main(sys.argv[1:])
