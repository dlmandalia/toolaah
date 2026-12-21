# ops/bench/pending_delivery: 5-yr EXPLAIN and burst20 for the pending-delivery report (CR-195)

`run.sh` measures the FR-157 pending-delivery report (M26, served by M25
`GET /v1/reports/pending-delivery`) on a 5-year dataset of at least 50,000 trades.
It produces the evidence that `04-lld/10-delta-v053-budgets.md` §1 names for this
location (G7 F-3 / C-053; issue #936, D-675):

- `bench_pending_delivery_all` and `_party`: `EXPLAIN (ANALYZE, BUFFERS, FORMAT TEXT)`
  and a serial (non-queued) timing pass for each;
- `bench_pending_delivery_burst20`: 20 concurrent callers over the real HTTP route,
  through core's 2-permit semaphore and its 3007 path.

It changes no product code, contract, LLD, Setting, permit, timeout or index. The only
writes are the seed rows in the target stack's own Postgres and the files in `--out`.

## Commands

Linux (WSL), on a running scratch stack (`evidence/CR-195/run.sh` brings one up as
`toolaah-cr195`, runs the e2e suite, then this bench, then `down -v`):

```
cd /home/dipen/toolaah-wt/435-cr-195-d-675
bash ops/bench/pending_delivery/run.sh toolaah-cr195 --out evidence/CR-195
bash ops/bench/pending_delivery/test.sh
```

Windows (PowerShell, through WSL; the Windows host has no Docker stack or Rust
toolchain, so the live run is Linux-only and Windows runs the offline tests):

```
wsl.exe -d Ubuntu -- bash -lc "cd /home/dipen/toolaah-wt/435-cr-195-d-675 && bash ops/bench/pending_delivery/test.sh"
wsl.exe -d Ubuntu -- bash -lc "cd /home/dipen/toolaah-wt/435-cr-195-d-675 && bash ops/bench/pending_delivery/run.sh toolaah-cr195"
```

Usage: `run.sh <project> [--out <dir>] [--trades N] [--parties N] [--callers N] [--burst-n N] [--serial-n N] [--core-url URL]`

| Flag | Default | Meaning |
|---|---|---|
| `<project>` | required | Compose project of a running test stack. Containers are found by the label `com.docker.compose.project=<project>`; no other project is touched. |
| `--out` | `evidence/CR-195` | Output directory. |
| `--trades` | 50400 | Seeded trades; at least 50,000. |
| `--parties` | 60 | Seeded client parties; at least 50. |
| `--callers` | 20 | Concurrent burst callers. |
| `--burst-n` | 200 | Total burst requests; at least 200. |
| `--serial-n` | 20 | Runs in each serial pass; at least 20. |
| `--core-url` | from `docker port` | Core base URL; by default the host port the project's `toolaah-core` publishes for 8080/tcp. |
| `--e2e-precondition` | off | Only make sure `legal_entity` id 1 exists, then exit 0. The e2e suite creates parties with `LEGAL_ENTITY_ID = 1` and `tests/site/seed.sql` seeds none, so on a fresh stack every `POST /v1/parties` is 422. One row (`CR195 LKS`), only when the table is empty. `evidence/CR-195/run.sh` runs it before the e2e suite, so this script stays the only writer to the scratch DB. |

## Guard

Before it writes anything or calls `docker`, `run.sh` refuses, with exit 2 and a
`refused:` line, the projects `toolaah-test`, `rakazo*`, `bullion*` and
`toolaah-rsc-pg`, and any name that is not a plain compose project name. A project with
no running `toolaah-postgres` or `toolaah-core` is also exit 2 (bring the stack up first).
The bench never runs `compose down`, `rm`, `stop` or `kill`.

## Exit codes

- `0`: `pass` is true (every verdict holds).
- `1`: a verdict failed; `summary.json` is still written.
- `2`: usage or guard error (bad flag, value below its floor, refused project, no stack); nothing is written.
- `3`: a tool failed (docker, psql, the seed, an EXPLAIN, the driver, or a missing input); no `summary.json`.

## What it does

1. **Seed** (as `postgres` in the stack's `toolaah-postgres`, one transaction of plain
   SQL with triggers enabled; skipped when `CR195-*` trades already exist), then `ANALYZE`:
   - one bench legal entity and `--parties` client parties `CR195P001..`;
   - `--trades` regular, unvoided silver trades with `trade_day` uniform over the 5 years
     ending on the run date, both sides, a skewed party mix (party 1 busiest), about 5%
     with `promised_date` null ('No date'), the rest promised 0 to 30 days after the trade
     day, qty 1 to 100 kg;
   - trades older than 90 days: 95% fully delivered, the rest split between pending and
     part-delivered; the last 90 days: 40% pending, 40% part-delivered, 20% delivered;
   - delivery is one receipt per trade and 1 or 2 bars allocated `RELEASED` (part-delivered:
     one bar of 20% to 80% of qty). The seed mix is this bench's choice (spec Assumptions).
2. **EXPLAIN** as `toolaah_app` (a real `psql -U toolaah_app` session; each file shows
   `select current_user` first). The statement is read from
   `crates/toolaah-read/src/pending_delivery/report.sql`, never re-typed, and prepared;
   `BEGIN_SQL` and `STATEMENT_TIMEOUT_SQL` are read from `store.rs` and run first in the
   transaction. `plan_cache_mode = force_custom_plan` so the plan uses the actual `$1`, as
   the product's unnamed statement does. All parties (`$1` null) go to
   `explain_5yr_all.txt`; the seeded party with the most trades to `explain_5yr_party.txt`.
   Each file has a header with the dataset counts, commit and date.
3. **Serial party-filtered pass in SQL**: `--serial-n` timed runs of the whole report
   transaction (`BEGIN`, `BEGIN_SQL`, `STATEMENT_TIMEOUT_SQL`, the statement, `COMMIT`; the
   sum of psql `\timing` lines) as `toolaah_app`, one at a time. HTTP takes no party
   parameter (R8: a party parameter is 400 2026), so the party-filtered path can only be
   timed in SQL; on the product it is reached only through WA actor resolution.
4. **Serial all-party pass over HTTP**: `--serial-n` requests one at a time.
5. **burst20**: `--callers` threads start together and share `--burst-n` requests.
   The request shape is `report()` in `tests/e2e/pending_delivery/tests.rs`:
   `GET /v1/reports/pending-delivery`, `X-Source: ui`, `X-Actor: holdout-e2e`, no query, no
   body. During the burst a psql `\watch 0.05` samples `pg_stat_activity` about every 50 ms
   and counts active `toolaah_app` backends whose query text holds the first line of
   `report.sql`. Core sends `report.sql` inside an outer projection
   (`select r.g_party = 1 ... from ( <report.sql> ) r`), so that line is inside the 1 kB
   `track_activity_query_size` prefix. The count of `event` rows with action
   `pending_delivery_timeout` is read before and after the burst.

Percentiles are **nearest-rank**: the `ceil(p/100 * n)`-th smallest value, no
interpolation. Latency is client wall time in ms.

## Output files (`--out`)

`summary.json`, `seed.json`, `explain_5yr_all.txt`, `explain_5yr_party.txt`,
`serial_sql.txt` (psql timing transcript), `serial_http.jsonl` and `burst.jsonl` (one line
per request: `t_start`, `ms`, `status`, `code_num`, `i`, `caller`, plus `error` on a
connection error, recorded as status 0), and `activity.txt` (`@act|<epoch>|<count>` samples).

## summary.json

| Field | Meaning |
|---|---|
| `unit`, `project`, `commit`, `date`, `os` | Run identity. |
| `nfr2_ms` | 1000: the §1 non-queued p95 budget. |
| `seed.trades`, `.parties`, `.buy`, `.sell` | Seeded `CR195-*` trades, distinct parties, per side. |
| `seed.delivered`, `.part_delivered`, `.pending` | Trades whose RELEASED weight is >= qty, > 0 and < qty, and 0. |
| `seed.no_date` | Trades with `promised_date` null. |
| `seed.older_than_90d`, `.older_than_90d_delivered` | The 90-day cut-off of the seed mix. |
| `seed.date_from`, `.date_to`, `.years` | `trade_day` range. |
| `seed.released_allocations`, `.db_trades_total` | Seeded RELEASED allocations; all trades in the DB (seed + e2e). |
| `seed.top_party_id`, `.top_party_trades` | The party used for the party-filtered plan and pass. |
| `explain.all_ms`, `explain.party_ms` | `Execution Time` of each EXPLAIN (null if missing). |
| `explain.all_current_user`, `.party_current_user` | `select current_user` in each file (`toolaah_app`). |
| `burst.callers`, `burst.n` | Callers and total requests. |
| `burst.p50_ms`, `.p95_ms`, `.p99_ms`, `.max_ms` | Burst latency; reported, no threshold (queued). |
| `burst.status_200`, `.status_503_3007`, `.status_other` | 200s; 503 with `code_num` 3007; anything else (incl. 503/3001, 504, connection errors). |
| `serial_all_http.*` | Same fields for the serial all-party HTTP pass. |
| `serial_party_sql.n`, `.p50_ms`, `.p95_ms`, `.p99_ms`, `.max_ms` | Serial party-filtered report transaction in SQL. |
| `semaphore.permits` | 2 (§1). |
| `semaphore.samples`, `.sample_interval_ms` | pg_stat_activity samples taken during the burst, and the 50 ms interval. |
| `semaphore.max_concurrent_report_statements` | Largest number of report statements active at once (expected <= 2). |
| `pending_delivery_timeout_events` | `pending_delivery_timeout` ledger events written during the burst; reported, no threshold. |
| `verdicts` | See below. |
| `pass` | AND of the four verdicts. |

Verdicts (thresholds come only from `04-lld/10-delta-v053-budgets.md` §1):

- `explain_within_nfr2`: both EXPLAIN execution times are present and <= 1000 ms.
- `serial_p95_within_nfr2`: the serial all-party HTTP pass has n >= 20, all 200, p95 <= 1000 ms,
  and the serial party-filtered SQL pass has n >= 20 and p95 <= 1000 ms.
- `semaphore_ok`: at least one sample was taken and the max concurrent report statements is <= 2.
- `burst_no_unexpected_status`: every burst response is 200 or 503 with `code_num` 3007.

Burst latency and 3007 counts have no threshold: the §1 p95 budget covers non-queued
runs only, and 3007 under a 20-caller burst is the 2 s acquire cap working. If p95 is over
1 s the LLD rule is "new ADR, not an ad-hoc index"; this bench does not change indexes.

## Offline tests

`test.sh` needs no Docker and no network. It checks nearest-rank percentiles, status
classification, the summary verdicts and exit codes on fixed inputs, the guard (every
forbidden name exits 2, prints a refusal, creates no file and makes no docker call),
usage errors, exit 3 on a docker failure, some static rules on `run.sh`, and this README.
