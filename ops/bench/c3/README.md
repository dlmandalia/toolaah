# ops/bench/c3: G7 C3 burst bench, two configs (U3.13)

`run.sh` runs the G7 C3 burst (F17, `04-lld/00-bench-hooks.md` §2) against a
live stack and checks the U3.13 gates in `04-lld/03-w3.md` §3: save p99 <=
500 ms under 20 parallel saves + 1 re-allot, re-allot visible p95 <= 1.5 s
under a coalesced 5-edit burst, BUSY 503 only beyond `ConcurrencyLimit(64)`,
claim acquire <= 250 ms, exactly one winner on a bar and a doc number
(NFR-16), core RSS (NFR-19), and the VPS-outage block of config 2. It changes
no product code and no Setting; the only writes are the bench's own requests,
`--out` and a temp dir.

U3.13 owns `ops/bench/c3/**`, `evidence/g7-c3/**` and `defects/D-550..559`.

## Commands

Linux (WSL):

```
cd /mnt/c/toolaah-wt/U3.13
bash ops/bench/c3/run.sh --config ops/bench/c3/bench.conf
bash ops/bench/c3/test.sh
```

Windows pwsh:

```
Set-Location C:\toolaah-wt\U3.13
wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/U3.13; bash ops/bench/c3/run.sh --config ops/bench/c3/bench.conf"
wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/U3.13; bash ops/bench/c3/test.sh"
```

Usage: `run.sh [--config <file>] [--config-only 1|2] [--out <dir>]`.

- The config is `--config`, else `$TOOLAAH_C3_CONF`, else
  `ops/bench/c3/bench.conf` (operator-local; start from `bench.conf.example`).
  With no config file the run prints a one-line reason, exits 2 and writes no
  `summary.json`.
- `--out` defaults to `evidence/g7-c3`; the run writes `<out>/summary.json`.
  The run log (one `PASS <gate>` / `FAIL <gate>` line per gate, plus `FLAG`
  lines) goes to stdout.
- `--config-only 1|2` runs one config; `pass` then stays false.
- Exit: 0 every gate run is PASS, 1 a gate FAILED, 2 usage or config error,
  3 a tool failed (for example a psql query).

## Config 1: normal stack (`db.sync_mode = vps`)

Pre-check: `/readyz` 200 and `pg_stat_replication` shows `standby_app_name`
streaming with flush lag <= 50 ms. RSS (`docker stats --no-stream`) and
commit-wait (`flush_lag` of the standby) are sampled once a second, plus once
after every burst round, through all three phases.

- **Phase A, write burst** (`AT-NFR-2-a` save part). Each round reads every
  trade's version, then starts the 20 `PATCH /trades/{id}` saves (fresh
  `Idempotency-Key`, `If-Match: <version>`) and 1 PATCH on `reallot_trade_id`
  back to back. Each save is timed with curl `time_total`. Gate `save_p99`:
  nearest-rank p99 <= 500 ms and no non-2xx other than 409; below n = 1,000
  the p99 is `indicative`. In the first round `race_n` bar allocations and
  `race_n` DO creates race; in the middle round `claim_n` `POST /wa/inbound`
  claims run alongside.
  - `claim_acquire`: every claim 202/200 in <= 250 ms, no 3004 BUSY.
  - `claim_lease`: every bench `msg_claim` row has `attempt_id = 1`,
    `lease_until` within 1 s of claim time + (62.85 s - `X-Elapsed-Ms`), and a
    re-post inside the lease gives 202 `IN_PROGRESS` with `attempts`
    unchanged. The 57.85 s deadline, take-over, sweeper and 45 s holding reply
    need minute-long waits and are listed in `not_applicable`.
  - `one_winner_bar` (`AT-NFR-16-a`): exactly one 2xx, the rest 4xx, and no
    `bar_id` with two live (`state <> 'REVERSED'`) allocations.
  - `one_winner_doc_no`: no duplicate `doc (kind, issuer_id, number)` and no
    DO create answered other than 2xx/4xx.
- **Phase B, 5-edit burst** (`AT-NFR-2-a` re-allot part). SSE
  `GET /trades/{reallot_trade_id}/events` stays open; each round sends the 5
  edit bodies back to back, each with the version the previous one returned.
  - `reallot_latest_wins`: per round the last `reallot` DONE event has a
    version >= the 5th edit's, and a final `GET /trades/{id}` shows the 5th
    edit's fields with `reallot_state = DONE`.
  - `reallot_p95`: `t_visible - t_commit` from `metric_latency` rows with
    `t_alloc_commit` set and `t_commit` inside the phase (M35 clock points,
    epoch ms), p95 <= 1.5 s.
- **Phase C, overload**. Holds `hold_path` long-polls (bridge bearer; no DB
  connection, F12) open and probes `probe_path` at 33, 64 and 65 requests in
  flight. Gate `overload`: no BUSY at <= `concurrency_limit`, 503 `BUSY` (3004)
  with `retry_after_ms` at 65, and every hold still in flight at each probe.
- `rss_peak` (`AT-NFR-19-a`): peak < `rss_alarm_mb`. Steady = median of the
  samples in the second half of phase A.

## Config 2: VPS outage (`04-lld/02-w2-standby.md` §6)

`outage_cmd` and `restore_cmd` are run as given (split on spaces, no shell).
A trap on EXIT/INT/TERM runs `restore_cmd` once if an outage is still on.

- **Block**: outage, wait for `/readyz` 503, one burst round. `block_3001`:
  every write 503 / 3001 `QUORUM_LOST`, zero 2xx. `no_degrade`:
  `SHOW synchronous_standby_names` is non-empty and unchanged during the
  outage and after recovery.
- **Stay down**: 5 more write + `/readyz` probes, 250 ms apart, all 3001 / 503
  (`stay_down`; `readyz_503_during_outage` covers every `/readyz` in the
  outage).
- **Recovery**: restore, then every 250 ms a `pg_stat_replication` sample,
  `/readyz` and one write. `recovery_gated`: no `/readyz` 200 and no 2xx write
  before a sample shows streaming with flush lag <= 50 ms, and ready within
  `recovery_timeout_s`. `recovery_ms` = restore to first `/readyz` 200.
- **In-flight COMMIT**: a burst round (its re-allot PATCH carries
  `X-Elapsed-Ms: 0`, `X-Budget-Ms: 500`) and 3 claims start, then the outage
  50 ms later. `inflight_3006`: every save is 503 / 3006 `HELD` (or 3001, or a
  2xx that returned before the outage started), at least one 3006.
  `deadline_3006`: the budget request is 503 / 3006. After recovery
  `late_commit_not_done`: no `msg_claim` row of a refused claim and no `outbox`
  row created between the pre-outage marker and the first ready is `DONE`.
- **Link flap**: outage and restore back to back; `flap`: the next write is
  3001, `/readyz` 503, then a gated recovery.

The bench never changes `site.toml`, the sync setting or any Setting, and
only reads from Postgres.

## Config keys

| Key | Default | Meaning |
|---|---|---|
| `source` | `live` | `live` or `fakes`; `pass` can be true only for `live`. |
| `base_url` | required | Core API base, e.g. `http://127.0.0.1:8080/v1`. |
| `readyz_url` | required | Readiness URL. |
| `save_trade_ids` | required | Comma list of >= 20 trade ids, one per parallel writer. |
| `save_body_file` | required | Burst PATCH body; `@ROUND@` = round number. |
| `reallot_trade_id` | required | Trade for the re-allot PATCH and the 5-edit burst. |
| `edit_body_files` | required | Comma list of 5 PATCH bodies with different values (`@ROUND@` filled). |
| `burst_rounds` | `50` | Write burst rounds (20 x 50 = 1,000 saves). |
| `edit_rounds` | `40` | 5-edit rounds (200 re-allots). |
| `hold_path` | `/wa/outbox?wait_ms=20000` | Long-poll that holds a slot. |
| `probe_path` | `/healthz` | Fast probe request. |
| `concurrency_limit` | `64` | Edge `ConcurrencyLimit`. |
| `bridge_token_file` | required | File with the bridge bearer (first line). Never env or argv. |
| `claim_body_file` | required | `POST /wa/inbound` body; `@MSG_ID@` and `@TS@` filled. |
| `claim_n` | `20` | Parallel claims in the write burst. |
| `race_bar_path` | required | Bar allocation race path, e.g. `/allotments/manual`. |
| `race_bar_body_file` | required | Body that allocates one bar. |
| `race_do_path` | required | Doc number race path, e.g. `/dos`. |
| `race_do_body_file` | required | Body of one DO create. |
| `race_n` | `20` | Parallel requests per race. |
| `psql_bin` | `psql` | psql binary. |
| `pg_dsn` | required | Primary DSN, read-only queries. |
| `standby_app_name` | `vps` | `pg_stat_replication.application_name` of the standby. |
| `docker_bin` | `docker` | docker binary. |
| `core_container` | `toolaah-core-1` | Container for `docker stats`. |
| `rss_steady_mb` | `665` | Steady RSS above this writes the RSS flag. |
| `rss_alarm_mb` | `850` | Peak RSS at or above this fails `rss_peak`. |
| `outage_cmd` | none | Cuts the VPS standby off (required for config 2). |
| `restore_cmd` | none | Brings it back (required for config 2). |
| `recovery_timeout_s` | `300` | Max seconds from restore to ready. |
| `curl_bin` | `curl` | curl binary. |
| `images` | none | Comma list of images whose `docker image inspect` ids go in `image_digests`. |

## summary.json

`{unit: "U3.13", commit, image_digests[], source, pass, numbers{config1, config2}}`
with the fields of the spec (`numbers.config1` save / re-allot / overload /
claim / race / RSS / commit-wait numbers; `numbers.config2` one bool per
outage row plus `recovery_ms`). A gate that did not run is `false` / `null`.

- `source`: `live` for a run against a real stack, `fakes` for a run whose
  tools are the test fakes.
- `pass`: true only when `source` is `live`, both configs ran and every gate is
  PASS. A fakes run always has `pass: false`.
- `rss_flag`: steady RSS > `rss_steady_mb` (`FLAG RSS steady <n> MB > 665 MB`
  in the log). A flag, not a failure.
- `commit_wait_flag`: p99 `flush_lag` > 50 ms
  (`FLAG Lakshmana: commit-wait p99 <n> ms > 50 ms` in the log). A flag, not a
  failure; never omitted.

`python3 -I ops/bench/c3/summary_check.py validate <summary.json>` checks every
field and type, and fails a `fakes` summary with `pass: true`.

## test.sh

`bash ops/bench/c3/test.sh` runs `run.sh` against the fakes in `fakes/`
(`curl`, `psql`, `docker`, `outage`, `restore`; no Postgres, VPS, docker or
network) with `fixtures/bench.conf.in`. Each case writes a `scenario` file
(latencies, status codes, SSE behaviour, query results, RSS samples) that the
fakes read; the fakes append to `calls.log`. It prints one `PASS <case>` /
`FAIL <case>` line per case (`AT-NFR-2-a`, `overload`, `claim`,
`AT-NFR-16-a`, `AT-NFR-19-a`, `commit_wait`, `config2`, `restore_safety`,
`no_config`, `help_lists_keys`, `U3_13_evidence_summary_json_complete`) and
exits non-zero on any failure. It takes a few minutes.

Live findings become `defects/D-550.md` onward (`03-w3.md` §2 format,
`found_by: U3.13`).
