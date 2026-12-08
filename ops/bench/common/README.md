# ops/bench/common: RSS / latency bench (U2.18, M35)

`bench_rss` drives the stack with the G7 mix, samples core RSS, reports
percentiles per path and applies the W2 exit gate (`04-lld/02-w2-ops.md` §3,
`04-lld/00-bench-hooks.md` §2). The binary is
`crates/toolaah-metrics/src/bin/bench_rss.rs` (std only).

U2.18 owns `ops/bench/common/**`. U3.11-15 own `ops/bench/c<n>/**` and call
these wrappers read-only with their own flags.

```
bash ops/bench/common/run.sh --target 127.0.0.1:8080          # Linux
pwsh -File ops\bench\common\run.ps1 --target 127.0.0.1:8080   # Windows
```

Both wrappers change to the repo root, run
`cargo run --release --locked -p toolaah-metrics --bin bench_rss -- <args>` and
exit with its exit code. They work from any directory.

## Flags

| Flag | Default | Meaning |
|---|---|---|
| `--target <host:port>` | `127.0.0.1:8080` | Core address. |
| `--duration-s <n>` | `1800` | Run length in seconds. |
| `--interval-s <n>` | `10` | Core RSS sample interval in seconds (M35 row, `01-budgets-edge.md`). |
| `--cgroup-file <path>` | none | cgroup v2 `memory.current` file to read core RSS bytes from. |
| `--bearer-file <path>` | none | File holding the bridge bearer for `/v1/wa/inbound`. Without it the AI burst is skipped and the report says so. Never read from an env var (ADR-014). |
| `--help` | | Print usage and exit 0. |

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Every gate line is PASS, ALARM or not measured. |
| 1 | At least one gate line is FAIL. |
| 2 | Usage error (unknown flag, bad value, unreadable bearer file), or `GET /v1/healthz` got no connection or no HTTP response (`bench_rss: stack not reachable at <target>: <reason>`). |

## Mix

All requests are timed client-side over HTTP/1.1, one connection each.
Non-2xx answers count as errors for the path and are not latency samples.

| Path | Request | Load |
|---|---|---|
| `ui_save` | `PATCH /v1/trades/{id}` (`If-Match`) | One back-to-back stream, plus 20 parallel saves per burst round every 5 s. |
| `allot_run` | `POST /v1/allotments/run` | 1 per burst round. |
| `upload` | `POST /v1/allotments/manual` | One 10 MB body in 64 KB chunks paced 25 ms apart (about 4 s in flight), starting after the first 10% of the run. |
| `ui_save_during_upload` | `PATCH /v1/trades/{id}` | UI saves sent while the upload is in flight. |
| `ai_inbound` | `POST /v1/wa/inbound` (bridge bearer) | 4 concurrent per round every 5 s. |

Per path the report gives n, errors, and nearest-rank (rank = ceil(q*n))
p50/p95/p99. Below n = 200 it prints `insufficient samples (n=<n>, need 200)`;
below n = 1,000 p99 is marked `indicative`. Each path keeps at most 1,000,000
samples (u32 microseconds, `SAMPLE_CAP_PER_PATH`); later ones are counted as
`dropped`.

## Gate

| Line | Limit | Source |
|---|---|---|
| RSS max | < 1 GiB (1,073,741,824 bytes) | W2 exit (03-hld-waves §2), NFR-19 |
| RSS steady | <= 665 MiB, median of samples after the first 10% of the run | NFR-19 (`trace.csv`) |
| RSS alarm | ALARM at >= 850 MiB; does not fail on its own | NFR-19 (`trace.csv`) |
| No RSS samples | FAIL | |
| `ui_save` p99 | <= 300 ms; n < 200 is FAIL | NFR-2 (`trace.csv`) |
| `ui_save_during_upload` p99 | <= 300 ms; n < 200 is FAIL | NFR-2 |
| NFR-1 | AI e2e t0->t7 p95 <= 8 s, max < 60 s; only when hop data exists, else `not measured` | `07-test-plan.md` |
| tool peak RSS | `VmHWM` <= 256 MiB on Linux; `not measured` elsewhere | U2.18 tool budget |

The RSS lines are measured from the product: core serves its own `VmRSS` as
`rss_bytes` in `GET /v1/status` (CR-099, Linux). Precondition: core must boot,
which needs its `Read` slot set; a prod core-bin with the slot unset exits 4
(`evidence/CR-099/defects.md`). Command:

```
bash ops/bench/common/run.sh --target 127.0.0.1:8080 --duration-s <n>
```

NFR-1 and the hops stay `not measured` until the follow-up CR adds
`GET /v1/status/hops`.

## Seam

Core RSS and the t0..t7 hops are read through one trait, `CoreSource`, marked
`// SEAM (U2.18):` in `bench_rss.rs`.

- RSS: core serves it as the top-level `rss_bytes` in `GET /v1/status`
  (CR-099): the core process `VmRSS` from `/proc/self/status`, read at request
  time, Linux only; the key is absent on other platforms. Every `--interval-s`
  the tool reads the first number after `"rss_bytes"` in that answer and the
  integer in `--cgroup-file`, and records the larger one. A sample with
  neither is counted as missing.
- Hops: no contract exposes them over HTTP yet, so the report prints
  `hops t0..t7: not available (see evidence/U2.18/defects.md)` and NFR-1 is
  `not measured`. The follow-up CR adds `GET /v1/status/hops`.

The gaps are written up in `evidence/U2.18/defects.md` and
`evidence/CR-099/defects.md`. When a hop source lands, only the `CoreSource`
implementation changes.
