# ops/bench/c2/d: histogram files (U3.12d)

U3.12d follows the histogram contract U3.12c shipped (`ops/bench/c2/c/README.md`,
section "Histogram (fixed contract for U3.12d)"; ADR-046). It reads, writes and
merges every histogram through U3.12c's `ops/bench/c2/c/hdr.py`, imported
read-only (`Histogram`, `encode`, `decode`, `merge`, `value_at_percentile`).
It never copies or changes `hdr.py` and writes no other histogram format.

## Files

| Role | Path | Written by | Count |
|---|---|---|---|
| U3.12c input (offset 0) | `evidence/g7-c2c/local-500.hdr` | U3.12c, read-only here | 500 |
| d-only output (offset 500) | `evidence/g7-c2d/local-500.hdr` | U3.12d | 500 |
| merged output | `evidence/g7-c2d/local-merged.hdr` | U3.12d | 1,000 |

The names are constants at the top of `c2d.py` (`C2C_HIST`, `D_HIST`,
`MERGED_HIST`); `run.sh` defaults `C2C_HISTOGRAM` and `C2D_EVIDENCE_DIR` to the
same paths.

## Format

All three files are the same format, one line each: the base64 of the
**HdrHistogram V2 compressed encoding** (zlib-deflated V2 payload, counts as
ZigZag LEB128), as `hdr.encode` writes and `hdr.decode` reads.

- lowestTrackableValue `1`
- highestTrackableValue `120000`
- numberOfSignificantValueDigits `3`
- unit milliseconds (t0 -> t7 `e2e_ms` from the driver)

A d sample above 120000 ms is recorded as 120000 and counted in
`numbers.clamped_samples`.

## Compatibility check

Before sending anything, `run.sh` decodes the U3.12c file and stops (not run,
`pass: false`) when it is missing, does not decode, or has `lowest`, `highest`
or `digits` different from the values above, or a count other than 500. The
message names the file or the field.

## Merge and percentiles

`hdr.merge(c2c, d)` sums the counts (it refuses mismatched parameters). The
merged p50, p95 and p99 are `hdr.value_at_percentile` on the merged histogram:
nearest rank, reported as the highest value equivalent to the bucket at that
rank (exact below 2048 ms, within 3 significant digits above). The merged p99
is labelled `non-indicative` (n = 1,000, 03-w3 §3). The d-only p50 and p95 are
nearest rank over the raw d samples, as U3.12c reports its own.
