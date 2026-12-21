# CR-193 M12 due-scan bench (G7 M-3)

EXPLAIN (ANALYZE, BUFFERS) and latency evidence for the M12 open-sale DUE scan on a 5-year dataset,
for the G7 perf sign-off blocker M-3 (CR-193, D-673). It benches the three queries that filter open
sell trades on `promised_date` against the run date:

| constant | source | parameters |
|---|---|---|
| `DUE_SELL_TRADES` | `crates/toolaah-alloc/src/pg/future_gate.rs` | `$1 = '2026-12-21'` (text) |
| `CANDIDATES` | `crates/toolaah-alloc/src/pg/commit.rs` | `$1` = heavy party (bigint), `$2 = '2026-12-21'` (text) |
| `NOT_DUE_UNTIL` | `crates/toolaah-alloc/src/pg/commit.rs` | same as `CANDIDATES` |

The SQL is read from the Rust constants at run time (`due_scan.py`, Rust's backslash-newline rule:
the newline and the next line's leading whitespace are dropped). There is no copy of the SQL here; a
missing or unparsable constant fails the run before a container starts.

## Run

Linux or WSL2, with `docker` and `python3` on the path:

| | command |
|---|---|
| bench | `bash ops/bench/due_scan/run.sh [--out DIR]` (default `evidence/CR-193`) |
| evidence | `bash evidence/CR-193/run.sh linux 2>&1 \| tee evidence/CR-193/linux.log` |
| tests | `python3 -m unittest ops/bench/due_scan/test_due_scan.py` |
| extracted SQL | `python3 ops/bench/due_scan/due_scan.py sql` |

A run takes about 5 minutes per phase at the baseline latency (212 executions per query: 10 warm-up, 1 EXPLAIN ANALYZE, 1 row check, 200 timed).

## What it never touches

`run.sh` starts one `postgres:16` container, `cr193-due-scan-<pid>`, with trust auth and no published
host port, and runs all SQL through `docker exec ... psql`. A `trap` on EXIT removes it with
`docker rm -f` on success and on failure. It never names, starts, stops or connects to
`toolaah-test`, `rakazo*`, `bullion*`, `toolaah-rsc-pg` or any other long-lived container, and it
reads neither `TOOLAAH_TEST_PG_URL` nor `TOOLAAH_TEST_DB_URL`.

## Dataset

`seed.sql` runs as the superuser after every `contracts/sql/*.sql` migration (byte-wise name order,
`ON_ERROR_STOP=1`). It uses plain inserts and one short-close stamp update through the existing
constraints and triggers (no `session_replication_role`, no disabled trigger, no dropped constraint),
then `ANALYZE`. Every random draw comes from `setseed(0.193)`; bench today is fixed at `2026-12-21`,
so a re-run gives the same rows.

- 60,000 `trade` rows, `trade_day` evenly spread from 2021-12-21 to 2026-12-21; buys and sells 50/50;
  40 counterparties, party 1 holding about 12% (the heavy party); silver and gold 50/50; qty is 1 to 4
  bars of the commodity's bar weight.
- void 3%, HOLD (`promised_date` null) 4%, otherwise `promised_date` = `trade_day` + 0..29 days.
- Dated trades due by today: 97% fully delivered, 2% short-closed (`k - 1` bars delivered, the rest
  stamped through the `0209` pair check and the `0225` over-stamp trigger), 1% open or part-delivered.
  Trades due after today are open or part-delivered 50/50.
- Deliveries are `RELEASED` (sell) or `RECEIVED` (buy) allocations, one bar each; 5% of delivered
  trades also carry a `REVERSED` allocation. Every bar sits on a receipt of a buy trade of the same
  commodity. About 140,000 allocations, 137,000 bars and 30,000 receipts, so `trade_delivery_v`
  aggregates a real history.
- About 270 sells match `DUE_SELL_TRADES` (the run checks 200 to 500). The benched party is the
  counterparty with the most trades; the run checks it has at least 20 due open sells and at least
  one open sell due after today. `summary.json` records every count and the party.

## Measurement

For each query and phase, one `psql` session as `toolaah_app`:

1. `PREPARE` the extracted SQL with its parameter types (`text` for dates, `bigint` for the party).
2. 10 warm-up `EXECUTE`s, discarded (after 5 the server may switch to a generic plan, as with sqlx's
   cached statements).
3. `EXPLAIN (ANALYZE, BUFFERS) EXECUTE ...`: the plan in use, written to `explain.txt`.
4. One `EXECUTE` whose rows are counted: `DUE_SELL_TRADES` and `CANDIDATES` must return rows,
   `NOT_DUE_UNTIL` a non-null date.
5. 200 timed `EXECUTE`s with `\timing on` (server round trip inside the container; docker-exec
   start-up is not timed). p50, p95, p99 and max are nearest-rank (index = ceil(q*n), 1-based), as in
   `ops/bench/settle/latency_gate.py`.

## Outputs and exit codes

`run.sh --out DIR` writes:

- `explain.txt`: per phase and query, a header naming the phase, query, source constant, parameters
  and `server_version`, the SQL, then the full `EXPLAIN (ANALYZE, BUFFERS)` output.
- `summary.json`: `pg_version`, `bench_today`, `seed`, `dataset` (counts, trade-day range, the
  benched party), `index_0227`, `budget_p99_ms` (50), `phases` (`before`, then `after` when `0227`
  exists; per query `source_file`, `constant`, `sql`, `params`, `n`, `rows`, `p50_ms`, `p95_ms`,
  `p99_ms`, `max_ms`, `seq_scan_on_trade`, `result_ok`), `budget_met` (every final p99 <= 50 ms),
  `results_ok` (every query of every phase has n = 200 and passed its result check) and `final_pass`
  (both).
- stdout is the log.

`ops/bench/due_scan/run.sh` exits 0 on `final_pass`; 1 when only the budget is missed (`budget_met`
false, `results_ok` true: a clean baseline); 2 on a setup or input error (constant extraction,
migration, seed, dataset shape); 3 when a result check failed. `evidence/CR-193/run.sh` exits 0 when
the baseline is recorded cleanly (bench exit 0 or 1) and the container is gone, and non-zero
otherwise. The budget is never relaxed: a missed budget stays `budget_met: false` and
`final_pass: false` in `summary.json`.

## Index decision and result

The before phase always runs without `contracts/sql/0227_trade_promised_date_due_ix.sql`. When that
file exists, the bench then applies it, runs `ANALYZE trade` and benches again as the after phase;
`final_pass` reads the after phase.

Result on this dataset: every p99 is over 50 ms (numbers in `evidence/CR-193/summary.json`), so the
budget is not met. This PR records that baseline and adds no index: a partial index on `trade` was
tried and does not help, because each plan's cost is `trade_delivery_v`'s `GROUP BY trade_id`
aggregate over every `allocation` joined to `bar`, which runs in full whatever `trade` index the
outer filter uses. The root cause is in `evidence/CR-193/defects.md`; the SQL fix and the passing
run are CR-199 (#945).
