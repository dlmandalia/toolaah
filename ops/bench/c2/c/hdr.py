"""U3.12c G7 C2 local path bench helper (04-lld/03-w3.md §3 row U3.12c, §1.3,
§4, §5). Python 3 standard library only; run as `python3 -I hdr.py`.

The histogram is HdrHistogram V2 compressed encoding, base64, values in
milliseconds, lowest 1, highest 120000, 3 significant digits (README.md has the
contract). U3.12d imports `encode`, `decode`, `merge` and `value_at_percentile`
read-only.

  hdr.py run --driver D --out O --count N --offset K --commit C [--digest X ...]
  hdr.py not-run --out O --count N --offset K --commit C --reason R [--digest X ...]
  hdr.py decode FILE
"""

import argparse
import base64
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

LOWEST = 1
HIGHEST = 120000
DIGITS = 3
HIST_FILE = "local-500.hdr"
COUNT = 500
MAX_REPLY_MS = 60000
WALL_CAP_S = 7200
RSS_CAP_MB = 512

V2_COOKIE = 0x1C849303
V2_COMPRESSED_COOKIE = 0x1C849304
# The reference writers set 0x10 in the word-size nibble; readers mask 0xf0 off.
COOKIE_FLAG = 0x10
HEADER = struct.Struct(">iiiiqqd")

# 03-w3 §4: only the max reply is visible through the driver line contract.
CLAIM_CHECKS = {
    "task_deadline_t0_57_85s": "not exposed by driver",
    "lease_until_t0_62_85s": "not exposed by driver",
    "cas_takeover_increments_attempt_id": "not exposed by driver",
    "stale_attempt_write_2008_rollback": "not exposed by driver",
    "sweeper_every_10s": "not exposed by driver",
    "holding_reply_45s_if_in_progress": "not exposed by driver",
    "max_reply_60s": "asserted",
    "commit_never_cancelled_unknown_held_3006": "not exposed by driver",
    "ack_at_commit_return": "not exposed by driver",
    "gate_only_unknown_startup": "not exposed by driver",
}

LINE = re.compile(r"^([^\t]+)\t([^\t]+)\t([0-9]+)$")


class Histogram:
    """HdrHistogram counts array (the Java AbstractHistogram index layout)."""

    def __init__(self, lowest=LOWEST, highest=HIGHEST, digits=DIGITS):
        if lowest < 1 or highest < 2 * lowest or not 0 <= digits <= 5:
            raise ValueError("bad histogram parameters: %r" % ((lowest, highest, digits),))
        self.lowest, self.highest, self.digits = lowest, highest, digits
        self.unit_magnitude = lowest.bit_length() - 1
        largest_single = 2 * 10**digits
        self.sub_bucket_count_magnitude = (largest_single - 1).bit_length()
        self.sub_bucket_half_count_magnitude = max(self.sub_bucket_count_magnitude - 1, 0)
        self.sub_bucket_count = 1 << self.sub_bucket_count_magnitude
        self.sub_bucket_half_count = self.sub_bucket_count // 2
        self.sub_bucket_mask = (self.sub_bucket_count - 1) << self.unit_magnitude
        untrackable, buckets = self.sub_bucket_count << self.unit_magnitude, 1
        while untrackable <= highest:
            untrackable <<= 1
            buckets += 1
        self.counts = [0] * ((buckets + 1) * self.sub_bucket_half_count)

    def params(self):
        return (self.lowest, self.highest, self.digits)

    def _bucket(self, value):
        return (value | self.sub_bucket_mask).bit_length() - self.unit_magnitude - self.sub_bucket_count_magnitude

    def index(self, value):
        b = self._bucket(value)
        sub = value >> (b + self.unit_magnitude)
        return ((b + 1) << self.sub_bucket_half_count_magnitude) + sub - self.sub_bucket_half_count

    def value_at(self, index):
        b = (index >> self.sub_bucket_half_count_magnitude) - 1
        sub = (index & (self.sub_bucket_half_count - 1)) + self.sub_bucket_half_count
        if b < 0:
            sub -= self.sub_bucket_half_count
            b = 0
        return sub << (b + self.unit_magnitude)

    def highest_equivalent(self, value):
        b = self._bucket(value)
        sub = value >> (b + self.unit_magnitude)
        size = 1 << (self.unit_magnitude + (b + 1 if sub >= self.sub_bucket_count else b))
        return (sub << (b + self.unit_magnitude)) + size - 1

    def record(self, value, count=1):
        if not 0 <= value <= self.highest:
            raise ValueError("value %d outside 0..%d" % (value, self.highest))
        self.counts[self.index(value)] += count

    def total(self):
        return sum(self.counts)


def _zigzag(n):
    v, out = (n << 1) ^ (n >> 63), bytearray()
    v &= (1 << 64) - 1
    for _ in range(8):
        if v < 0x80:
            out.append(v)
            return bytes(out)
        out.append((v & 0x7F) | 0x80)
        v >>= 7
    out.append(v)
    return bytes(out)


def _unzigzag(buf, pos):
    v, shift = 0, 0
    for i in range(9):
        b = buf[pos]
        pos += 1
        if i == 8:
            v |= b << 56
            break
        v |= (b & 0x7F) << shift
        shift += 7
        if b < 0x80:
            break
    return (v >> 1) ^ -(v & 1), pos


def encode(h):
    """Histogram -> base64 of the V2 compressed encoding."""
    used = [i for i, c in enumerate(h.counts) if c]
    limit = used[-1] + 1 if used else 1
    payload, i = bytearray(), 0
    while i < limit:
        c = h.counts[i]
        i += 1
        zeros = 0
        if c == 0:
            zeros = 1
            while i < limit and h.counts[i] == 0:
                zeros += 1
                i += 1
        payload += _zigzag(-zeros if zeros > 1 else c)
    raw = HEADER.pack(V2_COOKIE | COOKIE_FLAG, len(payload), 0, h.digits, h.lowest, h.highest, 1.0) + payload
    packed = zlib.compress(raw)
    return base64.b64encode(struct.pack(">ii", V2_COMPRESSED_COOKIE | COOKIE_FLAG, len(packed)) + packed).decode()


def decode(text):
    """base64 V2 compressed encoding -> Histogram. Raises ValueError on a bad blob."""
    blob = base64.b64decode(text.strip(), validate=True)
    cookie, size = struct.unpack(">ii", blob[:8])
    if cookie & ~0xF0 != V2_COMPRESSED_COOKIE:
        raise ValueError("not a V2 compressed histogram (cookie %#x)" % cookie)
    raw = zlib.decompress(blob[8 : 8 + size])
    cookie, length, offset, digits, lowest, highest, ratio = HEADER.unpack(raw[: HEADER.size])
    if cookie & ~0xF0 != V2_COOKIE or offset != 0 or ratio != 1.0:
        raise ValueError("unsupported V2 header (cookie %#x, offset %d, ratio %r)" % (cookie, offset, ratio))
    h = Histogram(lowest, highest, digits)
    buf, pos, end, i = raw, HEADER.size, HEADER.size + length, 0
    while pos < end:
        c, pos = _unzigzag(buf, pos)
        if c < 0:
            i += -c
        else:
            h.counts[i] = c
            i += 1
    return h


def merge(a, b):
    """New histogram with the summed counts; refuses mismatched parameters."""
    if a.params() != b.params():
        raise ValueError("histogram parameter mismatch (lowest, highest, digits): %r vs %r" % (a.params(), b.params()))
    m = Histogram(*a.params())
    m.counts = [x + y for x, y in zip(a.counts, b.counts)]
    return m


def value_at_percentile(h, pct):
    """HdrHistogram getValueAtPercentile: highest equivalent value at the rank."""
    total = h.total()
    want = max(1, math.ceil(min(max(pct, 0.0), 100.0) / 100.0 * total))
    seen = 0
    for i, c in enumerate(h.counts):
        seen += c
        if seen >= want:
            v = h.value_at(i)
            return v if pct == 0 else h.highest_equivalent(v)
    return 0


def nearest_rank(sorted_values, pct):
    if not sorted_values:
        return None
    return sorted_values[max(1, math.ceil(pct * len(sorted_values) / 100)) - 1]


def numbers_base(args):
    return {
        "n": 0,
        "p50_ms": None,
        "p95_ms": None,
        "max_ms": None,
        "wrong_path": 0,
        "bad_lines": 0,
        "clamped": 0,
        "wall_s": 0.0,
        "peak_rss_mb": None,
        "histogram": HIST_FILE,
        "hdr": {"lowest": LOWEST, "highest": HIGHEST, "digits": DIGITS, "unit": "ms"},
        "offset": args.offset,
        "count": args.count,
        "claim_checks": CLAIM_CHECKS,
    }


def write_summary(args, ok, numbers):
    summary = {
        "unit": "U3.12c",
        "commit": args.commit,
        "image_digests": sorted(set(args.digest)),
        "pass": ok,
        "numbers": numbers,
    }
    with open(os.path.join(args.out, "summary.json"), "w") as f:
        json.dump(summary, f, indent=2)
        f.write("\n")


def cmd_not_run(args):
    numbers = {"status": "not-run", "reason": args.reason}
    numbers.update(numbers_base(args))
    write_summary(args, False, numbers)
    return 1


def peak_rss_mb():
    kb = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss + resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    return round(kb / 1024, 1)


def cmd_run(args):
    cmd = ["timeout", str(WALL_CAP_S), args.driver, "--path", "local", "--offset", str(args.offset), "--count", str(args.count)]
    print("c2c: driver: %s" % " ".join(cmd))
    hist, samples = Histogram(), []
    bad = wrong = clamped = 0
    start = time.monotonic()
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, text=True)
    for line in proc.stdout:
        m = LINE.match(line.rstrip("\n"))
        if not m:
            bad += 1
            print("c2c: bad line: %r" % line[:200])
            continue
        if m.group(2) != "local":
            wrong += 1
            print("c2c: wrong path: %s %s" % (m.group(1), m.group(2)))
            continue
        ms = int(m.group(3))
        samples.append(ms)
        if ms > HIGHEST:
            clamped += 1
        hist.record(min(ms, HIGHEST))
    driver_exit = proc.wait()
    wall_s = round(time.monotonic() - start, 1)
    rss = peak_rss_mb()

    path = os.path.join(args.out, HIST_FILE)
    with open(path, "w") as f:
        f.write(encode(hist) + "\n")
    try:
        with open(path) as f:
            hist_count = decode(f.read()).total()
    except (OSError, ValueError, zlib.error, struct.error) as e:
        print("c2c: histogram does not decode: %s" % e)
        hist_count = None

    samples.sort()
    slow = sum(1 for v in samples if v >= MAX_REPLY_MS)
    failed = []
    if args.count != COUNT:
        failed.append("count %d != %d" % (args.count, COUNT))
    if len(samples) != COUNT:
        failed.append("n %d != %d" % (len(samples), COUNT))
    if wrong:
        failed.append("wrong_path %d" % wrong)
    if bad:
        failed.append("bad_lines %d" % bad)
    if driver_exit != 0:
        failed.append("driver exit %d" % driver_exit)
    if hist_count != COUNT:
        failed.append("histogram count %s != %d" % (hist_count, COUNT))
    if wall_s > WALL_CAP_S:
        failed.append("wall_s %.1f > %d" % (wall_s, WALL_CAP_S))
    if rss > RSS_CAP_MB:
        failed.append("peak_rss_mb %.1f > %d" % (rss, RSS_CAP_MB))
    if slow:
        failed.append("max reply >= %d ms on %d samples" % (MAX_REPLY_MS, slow))

    numbers = {"status": "ran"}
    if failed:
        numbers["reason"] = "; ".join(failed)
    numbers.update(numbers_base(args))
    numbers.update(
        n=len(samples),
        p50_ms=nearest_rank(samples, 50),
        p95_ms=nearest_rank(samples, 95),
        max_ms=samples[-1] if samples else None,
        wrong_path=wrong,
        bad_lines=bad,
        clamped=clamped,
        wall_s=wall_s,
        peak_rss_mb=rss,
    )
    write_summary(args, not failed, numbers)
    print("c2c: n %d p50 %s ms p95 %s ms max %s ms, wall %.1f s, peak rss %.1f MB" % (len(samples), numbers["p50_ms"], numbers["p95_ms"], numbers["max_ms"], wall_s, rss))
    if failed:
        print("c2c: FAIL: %s" % numbers["reason"])
        return 1
    print("c2c: PASS")
    return 0


def cmd_decode(args):
    with open(args.file) as f:
        h = decode(f.read())
    print(json.dumps({"count": h.total(), "lowest": h.lowest, "highest": h.highest, "digits": h.digits}))
    return 0


def main(argv):
    p = argparse.ArgumentParser(prog="hdr.py")
    sub = p.add_subparsers(dest="cmd", required=True)
    for name in ("run", "not-run"):
        s = sub.add_parser(name)
        s.add_argument("--out", required=True)
        s.add_argument("--count", type=int, required=True)
        s.add_argument("--offset", type=int, required=True)
        s.add_argument("--commit", required=True)
        s.add_argument("--digest", action="append", default=[])
        if name == "run":
            s.add_argument("--driver", required=True)
        else:
            s.add_argument("--reason", required=True)
    d = sub.add_parser("decode")
    d.add_argument("file")
    args = p.parse_args(argv)
    return {"run": cmd_run, "not-run": cmd_not_run, "decode": cmd_decode}[args.cmd](args)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
