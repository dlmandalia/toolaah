# CR-139 evidence: the `Units` and `Ingest` port slots set in core-bin (D-619)

- **Date:** 2026-12-13, 22:11-23:20 UTC
- **Host:** WSL2 (Linux 6.6.87.2-microsoft-standard-WSL2, x86_64, Ubuntu 24.04.4 LTS) on the
  Windows 11 PC. WSL2 counts as the Windows host.
- **Branch:** `factory/380-cr-139-d-619` at `d0409f24` (base `origin/main` `77a7c593`)

## Result

`crates/toolaah-core-bin/src/wire/units_ingest.rs` (`//! ORDER: 25`) sets the `Units` slot to the
`Deps.units` snapshot (the same `Arc` `app::start` loaded; no second load) and the `Ingest` slot to
`crate::wire::stock_alloc::PassIngest`. With no snapshot `Units` stays unset. Neither slot is
marked mock. All 5 `wire_units_ingest` tests pass against a live Postgres with no `SKIP db`
(`db-run.txt`), and the `wire_units_ingest` and `pg_slots` tests pass on Linux and Windows
(`linux.log`, `windows.log`). With the `wire` body emptied, all 5 tests fail (`red.log`).

## Commands (from the worktree root)

1. Real Postgres (`db-run.txt`), against the local test Postgres container on port 55433, whose
   `postgres` user has no password:

   ```
   TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL=postgres://postgres@127.0.0.1:55433/postgres \
     cargo test -p toolaah-core-bin --test wire_units_ingest -- --nocapture
   ```

   `running 5 tests` ... `test result: ok. 5 passed; 0 failed`. The DB test uses its own
   `cr139_units` schema and drops it.
2. Red (`red.log`): the body of `units_ingest::wire` replaced with `let _ = (b, deps);`, then the
   same command: `test result: FAILED. 0 passed; 5 failed`, naming
   `units_slot_is_the_deps_snapshot`, `units_unset_without_snapshot_ingest_set`,
   `ingest_slot_extracts`, `prod_list_has_no_units_or_ingest` and `units_slot_on_real_postgres`.
   The body was restored afterwards. `red.log` also keeps an earlier run with an unmarked stub
   (fixed-error `Units` and `Ingest`) in both slots: all 5 tests fail.
3. Linux: `bash evidence/CR-139/run.sh linux > evidence/CR-139/linux.log` (with
   `TOOLAAH_TEST_DB_URL` set as above).
4. Windows: from PowerShell, with `TOOLAAH_TEST_DB_URL` passed through `WSLENV`,
   `wsl -- bash -l <worktree>/evidence/CR-139/run.sh windows <worktree>` (`windows.log`).
5. `bash factory/checks.sh` from the worktree: `toolaah checks passed`.

## No secret values

The only connection URLs here have no userinfo password (`postgres://postgres@...`). The spec's
URL-and-password grep (acceptance criterion 11) over `evidence/CR-139/` finds nothing.
