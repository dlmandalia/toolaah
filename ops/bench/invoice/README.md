# Invoice benches (CR-198)

Latency of the v048 invoice txns on a **local PostgreSQL 16**, measured as `toolaah_app`. This is
a local measurement on a throwaway container, **not the G-VPS gate**: the budgets below are judged
on the real VPS, and a local p99 over budget is reported, never a failure.

The driver is `crates/toolaah-docs/tests/invoice_g7_races/bench.rs` (`invoice_g7_bench`), so it
runs the real `toolaah_docs::invoice::sql` statements in the `plan.rs` order with no new crate.
Each operation runs `n` times on one `toolaah_app` connection, sequentially. Every iteration gets
fresh fixtures, seeded on the owner connection outside the timed region; a timing is BEGIN through
COMMIT returning (std `Instant`). Percentiles are nearest-rank.

| Operation | Txn | p99 budget (ms) | p99 cap (ms) |
|---|---|---|---|
| `ingest` | `INGEST_PLAN` `with_booking` (2 bars) | 60 | — |
| `first_current` | `FIRST_CURRENT_PLAN` `savepoint_success` | 70 | 150 |
| `confirm` | `CONFIRM_UI_PLAN` `sheet_not_posted`, no DN | 85 | 150 |
| `confirm_dn_adjust` | the same, one ISSUED DN adjusted | 85 (supersede) | 150 |

Budgets are from `04-lld/09-delta-v048-budgets.md` §1 and include COMMIT.

## Run

```
docker run -d --rm --name cr198-pg16 -p 127.0.0.1:9480:5432 -e POSTGRES_HOST_AUTH_METHOD=trust postgres:16
TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:9480/postgres bash ops/bench/invoice/run.sh [out_dir]
```

It runs

```
cargo test -p toolaah-docs --features postgres --test invoice_g7_races -- invoice_g7_bench --include-ignored --nocapture --test-threads=1
```

writes the `CR198_BENCH_JSON` object to `<out_dir>/bench.json` (default `evidence/CR-198/`), prints
a table and exits with the cargo exit code. `CR198_BENCH_N` sets `n` (default 200; below 200 the
test fails). The test fails when any operation has an error or `n < 200`.

`bench.json`: `pg_version`, then per operation `n`, `errors`, `p50_ms`, `p95_ms`, `p99_ms`,
`max_ms` (`null` when no iteration succeeded), `budget_p99_ms` and `cap_p99_ms`.
