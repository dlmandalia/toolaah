# ops/bench/c2/d: G7 C2 local path, second 500 messages (U3.12d, M35/M36)

`run.sh` sends messages 500 to 999, one at a time (local permit 1), down the
local AI path through the local path driver. It saves the t0 -> t7 latencies as
the d-only HdrHistogram `evidence/g7-c2d/local-500.hdr`, merges it with
U3.12c's `evidence/g7-c2c/local-500.hdr` into
`evidence/g7-c2d/local-merged.hdr` (n = 1,000) and writes
`evidence/g7-c2d/summary.json`. The histogram files and format are in
[HISTOGRAM.md](HISTOGRAM.md); they follow U3.12c.

The real U3.12d run must come after U3.12c's real run: it needs U3.12c's
histogram.

```
bash ops/bench/c2/d/run.sh                  # Linux (WSL shell)
wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/U3.12d; bash ops/bench/c2/d/run.sh"   # Windows pwsh
bash ops/bench/c2/d/test.sh                 # self-test, fakes only
```

Bash and python3 standard library only (`c2d.py`, run with `python3 -I -B`, so
no bytecode is written next to `hdr.py`). It works from any cwd. It does not
start or configure the compose stack or the local model. Qwen is off by
default (ADR-025): a run needs the local step and `qwen` up on the stack.

## Exit codes

0 pass; 1 gate fail or not run; 2 usage error (any argument: `run.sh` takes no
flags; nothing is written).

## Driver contract (U3.02b)

`run.sh` has one seam constant at the top, the same driver U3.12c calls:

```
DEFAULT_DRIVER=tests/e2e/latency/ai/run-local.sh # SEAM (U3.12d): local AI path driver, owned by U3.02b
```

The runner calls it once, under `timeout 7200`:

```
<driver> --path local --offset 500 --count 500
```

The driver sends messages 500 to 999 of the harness's local-path message set
one at a time (U3.12c sends 0 to 499 with `--offset 0`, so the halves never
overlap). It prints exactly one stdout line per message:

```
<msg_id>\t<path>\t<e2e_ms>
```

tab-separated, where `e2e_ms` is the integer t0 -> t7 in milliseconds and
`path` is the AI step that answered. A line whose path is not `local` counts
in `numbers.wrong_path` and stays out of the histogram; any other line counts
in `numbers.bad_lines`. stderr goes to the log.

The driver contract exposes no claim / lease checks, so
`numbers.claim_lease_asserts` lists each 03-w3 §4 check as
`"not exposed by driver"`, except `max_reply_60s`, which the runner asserts
itself from the samples (`pass` / `fail`).

## Env overrides (tests only)

| Variable | Default | Meaning |
|---|---|---|
| `C2D_DRIVER` | `<repo>/tests/e2e/latency/ai/run-local.sh` | Local path driver. |
| `C2D_EVIDENCE_DIR` | `<repo>/evidence/g7-c2d` | Where `summary.json`, the two `.hdr` files and the log go. |
| `C2C_HISTOGRAM` | `<repo>/evidence/g7-c2c/local-500.hdr` | U3.12c histogram (read only). |

## Preflight

Before sending anything the runner stops at the first failure, prints one
line, writes `summary.json` with `pass: false`, `numbers.status: "not-run"`
and `numbers.reason`, and exits 1:

1. the driver is missing or not executable:
   `driver not found: <path> (U3.02b local path driver)`;
2. the U3.12c histogram is missing (`U3.12c histogram missing: <path> (U3.12c
   writes evidence/g7-c2c/local-500.hdr)`), does not decode, or is incompatible
   (`U3.12c histogram incompatible: <field> <got> != <want>` for `lowest`,
   `highest`, `digits` or `count`);
3. `docker compose -p toolaah ps --services --filter status=running` does not
   list `core`, `ai-adapter` and `qwen`:
   `stack not up: compose project toolaah services not running: <names>`.

## Gate

`pass: true` and exit 0 only when all hold; otherwise `pass: false`, exit 1,
and `numbers.reason` names every failed condition:

| Condition | Source |
|---|---|
| d_n = 500 and merged_n = 1,000 | 03-w3 §3 row U3.12d |
| wrong_path = 0, bad_lines = 0, driver exit 0 | 03-w3 §3 (local path) |
| `local-500.hdr` and `local-merged.hdr` saved and re-decode to 500 and 1,000 | 03-w3 §3 |
| wall_time_s <= 7200 (run start to end of the merge) | 03-w3 §3, §5 2 h cap |
| peak_rss_mb <= 512 (`getrusage` self + children) | 03-w3 §5 runner <= 512 MB |
| every d sample < 60000 ms | 03-w3 §4 max reply 60 s |

A reply over 12 s counts in `numbers.samples_over_12s` but does not fail the
gate on its own.

## Evidence

- `evidence/g7-c2d/summary.json`: exactly `unit` (`U3.12d`), `commit`,
  `image_digests` (sorted unique images of the running `toolaah` containers),
  `pass` and `numbers`. `numbers` holds `status` (`run` / `not-run`), `reason`
  (when `pass` is false), `host`, `d_n`, `d_p50_ms`, `d_p95_ms`, `merged_n`,
  `merged_p50_ms`, `merged_p95_ms`, `merged_p99_ms`, `merged_p99_label`
  (`non-indicative`), `samples_over_12s`, `clamped_samples`, `wrong_path`,
  `bad_lines`, `wall_time_s`, `peak_rss_mb`, `claim_lease_asserts`,
  `histograms` (`d`, `c2c`, `merged` paths), `hdr`, `offset` and `count`.
- `evidence/g7-c2d/local-500.hdr`, `evidence/g7-c2d/local-merged.hdr`: only
  from a run that got past the preflight.
- The run appends its output to `evidence/g7-c2d/windows.log` when
  `/proc/sys/kernel/osrelease` contains `microsoft` (WSL2), else to
  `evidence/g7-c2d/linux.log`.

A product fault a real run finds goes in `defects/D-547.md` to `D-549.md`
(03-w3 §2 format, `found_by: U3.12d`); it is not fixed here.

## Self-test

`bash ops/bench/c2/d/test.sh` runs every case against `fakes/run-local.sh`,
`fakes/docker` and the U3.12c fixtures in `fixtures/` (encoded with `hdr.py`;
the header of `test.sh` lists their contents), in temp dirs (never
`evidence/`). One `PASS`/`FAIL` line per case, non-zero exit on any failure.
Cases: `U3_12d_evidence_summary_json_complete`, `AT-NFR-1-a`, `AT-FR-120-a`,
`U3_12d_merge_counts`, `U3_12d_c2c_missing`, `U3_12d_c2c_incompatible`,
`U3_12d_c2c_unparseable`, `U3_12d_short_run`, `U3_12d_missing_driver`,
`U3_12d_qwen_not_running`, `U3_12d_bad_line_and_driver_exit`,
`U3_12d_cap_exceeded`, `U3_12d_c2c_read_only`, `U3_12d_usage`.
