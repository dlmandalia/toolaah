"""U3.12d G7 C2 local path bench helper, second 500 messages (04-lld/03-w3.md
§3 row U3.12d, §1.3, §4, §5). Python 3 standard library only; run as
`python3 -I -B c2d.py`.

Imports U3.12c's ops/bench/c2/c/hdr.py read-only for the histogram format
(HISTOGRAM.md). Preflights the driver, the U3.12c histogram and the stack, runs
the driver, saves the d-only and merged histograms and writes summary.json.

  c2d.py run --driver D --out O --c2c F --commit C --host H [--service S ...] [--digest X ...]

Exit codes: 0 pass; 1 gate fail or not run.
"""

import argparse
import json
import math
import os
import re
import resource
import struct
import subprocess
import sys
import time
import zlib

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.normpath(os.path.join(HERE, "..", "..", "..", ".."))
sys.path.insert(0, os.path.join(ROOT, "ops", "bench", "c2", "c"))
import hdr  # noqa: E402  (U3.12c, read-only)

# Histogram contract (HISTOGRAM.md, U3.12c README "Histogram (fixed contract for U3.12d)").
C2C_HIST = "evidence/g7-c2c/local-500.hdr"
D_HIST = "local-500.hdr"
MERGED_HIST = "local-merged.hdr"
LOWEST = 1
HIGHEST = 120000
DIGITS = 3

OFFSET = 500
COUNT = 500
MERGED_COUNT = 1000
SERVICES = ("core", "ai-adapter", "qwen")
OVER_MS = 12000
MAX_REPLY_MS = 60000
WALL_CAP_S = 7200
RSS_CAP_MB = 512

# 03-w3 §4: only the max reply is visible through the driver line contract.
CLAIM_CHECKS = (
    "task_deadline_t0_57_85s",
    "lease_until_t0_62_85s",
    "cas_takeover_increments_attempt_id",
    "stale_attempt_write_2008_rollback",
    "sweeper_every_10s",
    "holding_reply_45s_if_in_progress",
    "max_reply_60s",
    "commit_never_cancelled_unknown_held_3006",
    "ack_at_commit_return",
    "gate_only_unknown_startup",
)

LINE = re.compile(r"^([^\t]+)\t([^\t]+)\t([0-9]+)$")
DECODE_ERRORS = (OSError, ValueError, zlib.error, struct.error, IndexError)


def repo_path(p):
    p = os.path.abspath(p)
    return os.path.relpath(p, ROOT) if p.startswith(ROOT + os.sep) else p


def nearest_rank(sorted_values, pct):
    if not sorted_values:
        return None
    return sorted_values[max(1, math.ceil(pct * len(sorted_values) / 100)) - 1]


def load(path):
    with open(path) as f:
        return hdr.decode(f.read())


def merge(c2c, d):
    return hdr.merge(c2c, d)


def check_c2c(path):
    """None when the U3.12c histogram is usable, else the failure line."""
    if not os.path.isfile(path):
        return "U3.12c histogram missing: %s (U3.12c writes %s)" % (path, C2C_HIST)
    try:
        h = load(path)
    except DECODE_ERRORS as e:
        return "U3.12c histogram does not decode: %s: %s" % (path, e)
    bad = [
        "%s %s != %s" % (name, got, want)
        for name, got, want in (
            ("lowest", h.lowest, LOWEST),
            ("highest", h.highest, HIGHEST),
            ("digits", h.digits, DIGITS),
            ("count", h.total(), COUNT),
        )
        if got != want
    ]
    if bad:
        return "U3.12c histogram incompatible: %s (%s)" % (", ".join(bad), path)
    return None


def gate(d_n, merged_n, d_saved, merged_saved, wrong, bad, driver_exit, slow, wall_s, rss_mb):
    """The 03-w3 §3 / §4 / §5 pass rule; returns one line per failed condition."""
    failed = []
    if d_n != COUNT:
        failed.append("d_n %d != %d" % (d_n, COUNT))
    if merged_n != MERGED_COUNT:
        failed.append("merged_n %d != %d" % (merged_n, MERGED_COUNT))
    if wrong:
        failed.append("wrong_path %d" % wrong)
    if bad:
        failed.append("bad_lines %d" % bad)
    if driver_exit != 0:
        failed.append("driver exit %d" % driver_exit)
    if d_saved != COUNT:
        failed.append("d-only histogram reload %s != %d" % (d_saved, COUNT))
    if merged_saved != MERGED_COUNT:
        failed.append("merged histogram reload %s != %d" % (merged_saved, MERGED_COUNT))
    if wall_s > WALL_CAP_S:
        failed.append("wall_time_s %s > %d" % (wall_s, WALL_CAP_S))
    if rss_mb > RSS_CAP_MB:
        failed.append("peak_rss_mb %s > %d" % (rss_mb, RSS_CAP_MB))
    if slow:
        failed.append("max reply >= %d ms on %d samples" % (MAX_REPLY_MS, slow))
    return failed


def numbers_base(args):
    return {
        "host": args.host,
        "d_n": 0,
        "d_p50_ms": None,
        "d_p95_ms": None,
        "merged_n": 0,
        "merged_p50_ms": None,
        "merged_p95_ms": None,
        "merged_p99_ms": None,
        "merged_p99_label": "non-indicative",
        "samples_over_12s": 0,
        "clamped_samples": 0,
        "wrong_path": 0,
        "bad_lines": 0,
        "wall_time_s": 0.0,
        "peak_rss_mb": None,
        "claim_lease_asserts": {k: "not exposed by driver" for k in CLAIM_CHECKS},
        "histograms": {
            "d": repo_path(os.path.join(args.out, D_HIST)),
            "c2c": repo_path(args.c2c),
            "merged": repo_path(os.path.join(args.out, MERGED_HIST)),
        },
        "hdr": {"lowest": LOWEST, "highest": HIGHEST, "digits": DIGITS, "unit": "ms"},
        "offset": OFFSET,
        "count": COUNT,
    }


def write_summary(args, ok, numbers):
    summary = {
        "unit": "U3.12d",
        "commit": args.commit,
        "image_digests": sorted(set(args.digest)),
        "pass": ok,
        "numbers": numbers,
    }
    with open(os.path.join(args.out, "summary.json"), "w") as f:
        json.dump(summary, f, indent=2)
        f.write("\n")


def not_run(args, reason):
    print("c2d: NOT RUN: %s" % reason)
    numbers = {"status": "not-run", "reason": reason}
    numbers.update(numbers_base(args))
    write_summary(args, False, numbers)
    return 1


def peak_rss_mb():
    kb = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss + resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    return round(kb / 1024, 1)


def save(h, path):
    with open(path, "w") as f:
        f.write(hdr.encode(h) + "\n")
    try:
        return load(path).total()
    except DECODE_ERRORS as e:
        print("c2d: %s does not decode: %s" % (path, e))
        return None


def cmd_run(args):
    start = time.monotonic()
    for name in (D_HIST, MERGED_HIST):
        p = os.path.join(args.out, name)
        if os.path.exists(p):
            os.remove(p)

    if not (os.path.isfile(args.driver) and os.access(args.driver, os.X_OK)):
        return not_run(args, "driver not found: %s (U3.02b local path driver)" % args.driver)
    problem = check_c2c(args.c2c)
    if problem:
        return not_run(args, problem)
    down = [s for s in SERVICES if s not in args.service]
    if down:
        return not_run(args, "stack not up: compose project toolaah services not running: %s" % " ".join(down))

    cmd = ["timeout", str(WALL_CAP_S), args.driver, "--path", "local", "--offset", str(OFFSET), "--count", str(COUNT)]
    print("c2d: driver: %s" % " ".join(cmd))
    own, samples = hdr.Histogram(LOWEST, HIGHEST, DIGITS), []
    bad = wrong = clamped = 0
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, text=True)
    for line in proc.stdout:
        m = LINE.match(line.rstrip("\n"))
        if not m:
            bad += 1
            print("c2d: bad line: %r" % line[:200])
            continue
        if m.group(2) != "local":
            wrong += 1
            print("c2d: wrong path: %s %s" % (m.group(1), m.group(2)))
            continue
        ms = int(m.group(3))
        samples.append(ms)
        if ms > HIGHEST:
            clamped += 1
        own.record(min(ms, HIGHEST))
    driver_exit = proc.wait()

    merged = merge(load(args.c2c), own)
    d_saved = save(own, os.path.join(args.out, D_HIST))
    merged_saved = save(merged, os.path.join(args.out, MERGED_HIST))
    wall_s = round(time.monotonic() - start, 1)
    rss = peak_rss_mb()

    samples.sort()
    slow = sum(1 for v in samples if v >= MAX_REPLY_MS)
    failed = gate(len(samples), merged.total(), d_saved, merged_saved, wrong, bad, driver_exit, slow, wall_s, rss)

    numbers = {"status": "run"}
    if failed:
        numbers["reason"] = "; ".join(failed)
    numbers.update(numbers_base(args))
    numbers.update(
        d_n=len(samples),
        d_p50_ms=nearest_rank(samples, 50),
        d_p95_ms=nearest_rank(samples, 95),
        merged_n=merged.total(),
        merged_p50_ms=hdr.value_at_percentile(merged, 50),
        merged_p95_ms=hdr.value_at_percentile(merged, 95),
        merged_p99_ms=hdr.value_at_percentile(merged, 99),
        samples_over_12s=sum(1 for v in samples if v > OVER_MS),
        clamped_samples=clamped,
        wrong_path=wrong,
        bad_lines=bad,
        wall_time_s=wall_s,
        peak_rss_mb=rss,
    )
    numbers["claim_lease_asserts"]["max_reply_60s"] = "fail" if slow else "pass"
    write_summary(args, not failed, numbers)
    print(
        "c2d: d n %d p50 %s ms p95 %s ms; merged n %d p50 %s ms p95 %s ms p99 %s ms (non-indicative); wall %.1f s, peak rss %.1f MB"
        % (len(samples), numbers["d_p50_ms"], numbers["d_p95_ms"], numbers["merged_n"], numbers["merged_p50_ms"],
           numbers["merged_p95_ms"], numbers["merged_p99_ms"], wall_s, rss)
    )
    if failed:
        print("c2d: FAIL: %s" % numbers["reason"])
        return 1
    print("c2d: PASS")
    return 0


def main(argv):
    p = argparse.ArgumentParser(prog="c2d.py")
    sub = p.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("run")
    s.add_argument("--driver", required=True)
    s.add_argument("--out", required=True)
    s.add_argument("--c2c", required=True)
    s.add_argument("--commit", required=True)
    s.add_argument("--host", required=True, choices=("linux", "windows"))
    s.add_argument("--service", action="append", default=[])
    s.add_argument("--digest", action="append", default=[])
    args = p.parse_args(argv)
    return cmd_run(args)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
