# CR-128 evidence: the Postgres M02 ledger (`PgLedger`) and a real `prod_ledger` (D-608)

- **Date:** 2026-12-13, 11:20-11:45 UTC
- **Host:** WSL2 (Linux 6.6.87.2-microsoft-standard-WSL2, x86_64), the Windows PC's WSL2 Docker
  daemon. WSL2 counts as the Windows host.
- **Branch:** `factory/368-cr-128-d-608` (base `origin/main` `958fb72a`)

## Result

`toolaah_ledger::pg::PgLedger` is the single `impl Ledger`, and `deps_prod::prod_ledger` returns it
over `PgDb::reads()`. Against the `toolaah-test` Postgres primary (with its sync standby), all 7
`ledger_pg` tests and all 3 `app_deps` tests pass, with no `SKIP db` (`db-run.txt`).

## Steps run (from the worktree root)

1. `bash tests/stack-secrets.sh`: created the four git-ignored files in `tests/.secrets/`
   (only the names were printed).
2. `docker compose -f compose.test.yml --profile db up -d --wait`: both containers in compose
   project `toolaah-test` (`toolaah-postgres`, `toolaah-postgres-standby`) were healthy.
3. With `TOOLAAH_REQUIRE_PG=1` (so a skip panics) and
   `TOOLAAH_TEST_DB_URL=postgres://postgres:<tests/.secrets/pg_super_password>@127.0.0.1:55432/toolaah_test`
   (the password was read from the file into the variable and never printed):

   ```
   cargo test -p toolaah-core-bin --test ledger_pg -- --nocapture
   cargo test -p toolaah-core-bin --test app_deps -- --nocapture
   ```

   Output (full text in `db-run.txt`):

   ```
   running 7 tests
   test append_then_head ... ok
   test invalid_json_is_validation_with_no_write ... ok
   test prod_deps_builds_and_setting_set_appends ... ok
   test reverse_and_verify ... ok
   test reverse_missing_is_not_found ... ok
   test rollback_leaves_no_trace ... ok
   test verify_detects_tamper ... ok

   test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 7.84s

   running 3 tests
   test start_without_deps_or_pgdb_exits_4_naming_pgdb ... ok
   test settings_load_latest_and_set_adds_a_version_row ... ok
   test outbox_enqueues_a_row_in_a_pg_tx ... ok

   test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 16.38s
   ```

   Each test works on its own `u2_01_cr128_*` schema and drops it.
4. Red check (not committed): with the JSON canonical-form step bypassed in `PgLedger`, 5 of the
   7 tests failed. `verify_chain` returned `INTERNAL verify_chain: break at seq 1: hash mismatch`
   on chains whose JSON was in non-canonical spacing (the `setting.set` chain included), and
   invalid JSON gave `INTERNAL` from the insert, not `VALIDATION`. The step was restored before
   the run in step 3.
5. `docker compose -f compose.test.yml --profile db down -v`: `docker compose -p toolaah-test ps -a`
   is empty and no `toolaah-test` volume is left. `docker ps` lists the same 8 containers of
   other projects before and after. Only project `toolaah-test` was touched.

## Findings

1. **5-round-trip head lock.** The `Tx` port reads only `bigint` (`fetch_i64`) and binds only
   `I64 | Text | Bool` (evidence/CR-051/defects.md (b)). So `PgLedger` takes the head as
   `SELECT last_seq .. FOR UPDATE` plus four 8-byte `last_hash` chunks, which is 5 round trips
   where one statement would do. Under the lock it then runs the insert and the head update,
   so 7 statements in all. Widening `Tx`/`Param` is a contracts CR and is not done here.
2. **Other head writers hash raw JSON text.** `PgLedger` hashes `before`, `after` and
   `unit_snapshot` in Postgres's `jsonb::text` form, which is the text `verify_chain` reads back.
   Writers that move `ledger_head` without `PgLedger` hash the caller's raw text but store it as
   `jsonb`. These include the `toolaah-notes` settle chain (`PgSettleStore::head_write` with
   `ledger_event_hash`) and the toolaah-outbox booking-post and delivery head writes. When their
   JSON is not already in canonical form (for example `json!(..).to_string()`, which has no space
   after `:`), `verify_chain` reports a hash mismatch at their first such event. This is a
   follow-up defect and is not fixed here: those writers should canonicalise the same way or
   go through `PgLedger`.
3. **Next stop for prod start.** `prod_deps` now builds `DepPorts` over the real ledger
   (`prod_deps_builds_and_setting_set_appends`), so core gets past the CR-125 ledger exit 4.
   A live start would next exit 4 at `StateBuilder::build(Mode::Prod)` on the unset prod port
   slots listed in evidence/CR-125/README.md item 3, along with D-606 (bridge) and D-607 (seed).
   No live stack start was run for this CR.

## No secret values

No file here has a connection URL with a password in it, or a `key=value` password: the
spec's URL-and-password grep over `evidence/CR-128/` finds nothing. The one URL above shows the
password as `<tests/.secrets/pg_super_password>`. For each of the four files in
`tests/.secrets/`, `grep -rF "$(cat <file>)" evidence/CR-128` finds nothing (exit 1 for each).
