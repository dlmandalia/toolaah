# CR-132 evidence: the Postgres M35 store (`PgMetricsStore`) and port type `PgMetrics` (D-612)

- **Date:** 2026-12-13, 13:55-14:10 UTC
- **Host:** WSL2 (Linux 6.6.87.2-microsoft-standard-WSL2, x86_64), the Windows PC's WSL2 Docker
  daemon. WSL2 counts as the Windows host.
- **Branch:** `factory/373-cr-132-d-612` (base `origin/main` `f85a1c2f`)

## Result

`toolaah_metrics::pg::PgMetricsStore` is the Postgres `MetricsStore` (one INSERT per method on
sql/0013 `metric_latency`, `metric_rss` and `ai_attempt`), and `pg::PgMetrics` =
`MetricsRecorder<PgMetricsStore>` is the `Metrics` port over it (`pg::pg_metrics(pool)`). Against
the `compose.test.yml` db profile Postgres, all 5 tests of the `pg` target pass, with no `SKIP`
line (`db-run.txt`).

## Steps run (from the worktree root)

1. Stack and secrets. The `compose.test.yml` db profile has a fixed compose project
   (`toolaah-test`) and host port (`127.0.0.1:55432`), and it was already up and healthy, started
   by another factory job (`toolaah-test-toolaah-postgres-1` and `-standby-1`, "Up 37 minutes
   (healthy)"). A second `up -d --wait` from this worktree would have clashed on the port, so this
   run used that stack. The password was read from the `tests/.secrets/pg_super_password` that
   stack was started with (`bash tests/stack-secrets.sh` output), straight into the variable,
   and never printed.
2. With `TOOLAAH_REQUIRE_PG=1` (so a skip panics) and
   `TOOLAAH_TEST_DB_URL=postgres://postgres:<tests/.secrets/pg_super_password>@127.0.0.1:55432/toolaah_test`:

   ```
   cargo test -p toolaah-metrics --features postgres --test pg -- --nocapture
   ```

   Output (full text in `db-run.txt`):

   ```
   running 5 tests
   test metrics_pg::missing_table_is_internal_with_a_fixed_detail ... ok
   test metrics_pg::ai_attempt_all_set_then_optionals_unset ... ok
   test metrics_pg::invalid_rows_are_validation_and_write_nothing ... ok
   test metrics_pg::latency_mixed_stamps_read_back_column_by_column ... ok
   test metrics_pg::rss_reads_back_with_at_from_now ... ok

   test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.77s
   ```

   Each test works on its own `cr132_<name>_<pid>` schema and drops it at the end.
3. Red check (not committed): with the three `MetricsStore` methods of `PgMetricsStore` replaced
   by `std::future::ready(Ok(()))`, 4 of the 5 tests failed:
   - `metrics_pg::latency_mixed_stamps_read_back_column_by_column` (0 rows read back, not 1)
   - `metrics_pg::rss_reads_back_with_at_from_now` (0 rows read back, not 1)
   - `metrics_pg::ai_attempt_all_set_then_optionals_unset` (no rows read back)
   - `metrics_pg::missing_table_is_internal_with_a_fixed_detail` (`Ok` where `INTERNAL` was due)

   `invalid_rows_are_validation_and_write_nothing` still passed, as it should: validation runs
   before the store. The store was restored before the run in step 2. The red run's tests
   panicked before dropping their schemas; the 4 `cr132_*` schemas it left were dropped by hand,
   and `select count(*) from pg_namespace where nspname like 'cr132_%'` is 0.
4. `down -v` was **not** run: the stack belongs to another job that was still using it. Only
   `cr132_*` schemas were created, and none is left.

## Findings

1. **Stamp units.** `LatencyRow` documents its stamps as ms (contracts/ports/src/dto.rs) while
   sql/0013 says monotonic microseconds. The store writes the value as given, as the spec says; it
   does not block this CR. Settling the unit is a contracts change.
2. **Not wired.** `toolaah-metrics` is still not a dependency of core-bin and the `Metrics` port
   slot is not filled; that is the M00 CR's work.

## No secret values

No file here has a connection URL with a password in it: `grep -rEn "postgres://[^<]*:[^<@]+@"
evidence/CR-132/` finds nothing (exit 1). The one URL shows the password as
`<tests/.secrets/pg_super_password>`. For each of the four `tests/.secrets/*` files of the stack
used, `grep -rF "$(cat <file>)" evidence/CR-132` finds nothing (exit 1 for each).
