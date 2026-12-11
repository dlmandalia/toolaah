# ops/bench/c2/c: G7 C2 local path, first 500 messages (U3.12c, M35/M36)

`run.sh` sends 500 messages, one at a time (local permit 1), down the local AI
path through the local path driver, saves the t0 -> t7 latencies as an
HdrHistogram in `evidence/g7-c2c/local-500.hdr` and writes
`evidence/g7-c2c/summary.json` with the gate result. U3.12d sends the second
500 and merges the two histograms.

```
bash ops/bench/c2/c/run.sh [flags]          # Linux (WSL shell)
wsl -d Ubuntu -- bash -lc "cd <worktree>; bash ops/bench/c2/c/run.sh"   # Windows pwsh
bash ops/bench/c2/c/test.sh                 # self-test, fakes only
```

Bash and python3 standard library only (`hdr.py`, run with `python3 -I`). It
works from any cwd. It does not start or configure the compose stack or the
local model. Qwen is off by default (ADR-025): a run needs the local step
enabled on the stack, otherwise the replies come from another step and the
run fails on `wrong_path`.

## Flags and exit codes

| Flag | Default | Meaning |
|---|---|---|
| `--driver <path>` | `tests/e2e/latency/ai/run-local.sh` (`DEFAULT_DRIVER`) | Local path driver. |
| `--out <dir>` | `evidence/g7-c2c` | Where `summary.json`, `local-500.hdr` and the log go. |
| `--count <n>` | `500` | Messages to send. Only for small self-test runs: a run with any other count never passes. |
| `--offset <n>` | `0` | First message index. |
| `--help` | | Usage, exit 0. |

Exit codes: 0 pass; 1 gate fail or not run; 2 usage error (unknown flag or a
bad value; nothing written).

The full output is also written to `<out>/linux.log`, or `<out>/windows.log`
when `/proc/version` contains `microsoft` (WSL2 counts as the Windows host,
03-w3 §1.3). A run overwrites only its own host's log.

## Driver contract (U3.02b)

`run.sh` has one seam constant at the top:

```
DEFAULT_DRIVER=tests/e2e/latency/ai/run-local.sh # SEAM (U3.12c): local AI path driver, owned by U3.02b
```

U3.02b ships an executable at that path, or the constant is changed in this
one line. The runner calls it once:

```
<driver> --path local --offset <o> --count <n>
```

The driver sends messages `<o>` to `<o> + <n> - 1` one at a time (local permit
1; the runner never starts two drivers) and forcing the traffic onto the local
step is its job. It prints exactly one line per message to stdout:

```
<msg_id>\t<path>\t<e2e_ms>
```

tab-separated, where `e2e_ms` is the integer t0 -> t7 in milliseconds on the
bridge clock and `path` is the AI step that answered (`local` expected).
stderr is passed through to the log. The runner caps the driver at 7,200 s
(`timeout 7200`).

Message ranges: U3.12c sends offsets 0 to 499 (`--offset 0`), U3.12d sends
500 to 999 (`--offset 500`).

## Histogram (fixed contract for U3.12d)

- File: `<out>/local-500.hdr`, one line, the base64 of the HdrHistogram **V2
  compressed encoding**: compressed cookie `0x1c849304` (written as
  `0x1c849314`, the 0x10 word-size flag the reference writers set; readers
  mask `0xf0` off), the length, then a zlib-deflated V2 payload: cookie
  `0x1c849303` (written `0x1c849313`), payload length, normalizing index offset
  0, the parameters below, then the counts as ZigZag LEB128 with zero runs as
  negative counts.
- Parameters: lowestTrackableValue `1`, highestTrackableValue `120000`,
  numberOfSignificantValueDigits `3` (3 significant digits), unit
  **milliseconds**, integerToDoubleConversionRatio `1.0`.
- A sample above 120000 ms is recorded as 120000 and counted in
  `numbers.clamped` (it also fails the max reply check).
- `hdr.py` exposes `Histogram`, `encode(h)`, `decode(text)`, `merge(a, b)`
  (sums counts, raises `ValueError` on mismatched lowest / highest / digits)
  and `value_at_percentile(h, pct)`. U3.12d imports it read-only:

```
import sys; sys.path.insert(0, "ops/bench/c2/c"); import hdr
h = hdr.merge(hdr.decode(open("evidence/g7-c2c/local-500.hdr").read()), own)
```

`python3 -I ops/bench/c2/c/hdr.py decode <file>` prints the count and
parameters.

## Preflight

Before any load, the runner stops without starting the driver, writes
`summary.json` with `pass: false`, `numbers.status: "not-run"` and
`numbers.reason`, and exits 1 when:

1. the driver is missing or not executable: `driver not found: <path> (U3.02b local path driver)`;
2. `python3` is missing: `python3 not found`;
3. `docker ps --filter label=com.docker.compose.project=toolaah` lists no
   running container (or there is no `docker`):
   `stack not up: compose project toolaah has no running containers`.

## summary.json and gate

Exactly `unit` (`U3.12c`), `commit` (`git rev-parse HEAD`), `image_digests`
(sorted unique `docker inspect --format '{{.Image}}'` of the running
`toolaah` containers; empty only when the stack is not up), `pass` and
`numbers`: `status` (`ran` / `not-run`), `reason` (when not run or failed),
`n`, `p50_ms`, `p95_ms` (nearest rank over the raw samples, 00-bench-hooks
§2), `max_ms`, `wrong_path`, `bad_lines`, `clamped`, `wall_s`, `peak_rss_mb`
(`getrusage` self + children `ru_maxrss`), `histogram` (`local-500.hdr`),
`hdr` (`{lowest: 1, highest: 120000, digits: 3, unit: "ms"}`), `offset`,
`count` and `claim_checks`. No p99 here: that is U3.12d's, after the merge.

A line that does not match the contract counts in `bad_lines`; a line whose
path is not `local` counts in `wrong_path` and stays out of the histogram.

`pass: true` and exit 0 only when all hold, else `pass: false`, exit 1 and
`numbers.reason` names every failed condition:

| Condition | Source |
|---|---|
| count = 500 and n = 500 | 03-w3 §3 row U3.12c, §5 (500 x 8 s, permit 1) |
| wrong_path = 0, bad_lines = 0, driver exit 0 | 03-w3 §3 (local path) |
| `local-500.hdr` written and decodes to count 500 | 03-w3 §3 "HDR histogram saved" |
| wall_s <= 7200 | 03-w3 §3 "<= 2 h", §5 2 h cap |
| peak_rss_mb <= 512 | 03-w3 §5 "<= 512 MB runner" (runner + driver) |
| every sample < 60000 ms | 03-w3 §4 max reply 60 s |

The other §4 claim / lease checks are not exposed by the driver contract;
`numbers.claim_checks` lists each one as `"not exposed by driver"` and the max
reply as `"asserted"`.

A product fault a real run finds goes in `defects/D-544.md` to `D-546.md`
(03-w3 §2 format, `found_by: U3.12c`); it is not fixed here.

## Self-test

`bash ops/bench/c2/c/test.sh` runs every case against `fakes/run-local.sh`
and `fakes/docker` in temp dirs (never `evidence/`). One `PASS`/`FAIL` line
per case, non-zero exit on any failure. Cases: `AT-NFR-1-a`, `AT-FR-120-a`,
`U3_12c_evidence_summary_json_complete`, `U3_12c_hdr_roundtrip`,
`U3_12c_hdr_percentiles`, `U3_12c_hdr_merge`, `U3_12c_missing_driver`,
`U3_12c_stack_not_up`, `U3_12c_short_run`, `U3_12c_count_not_500`,
`U3_12c_bad_line_and_driver_exit`, `U3_12c_usage`.
