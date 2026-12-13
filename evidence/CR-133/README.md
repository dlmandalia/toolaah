# CR-133 evidence: the M26 `Read` port over Postgres (D-613)

- **Date:** 2026-12-13, 15:12-15:16 UTC
- **Host:** WSL2 (Linux 6.6.87.2-microsoft-standard-WSL2, x86_64, Ubuntu 24.04.4), the Windows
  PC's WSL2 Docker daemon. WSL2 counts as the Windows host; `windows.log` is the same script
  launched from Windows (`cmd.exe -> wsl.exe -d Ubuntu`).
- **Branch:** `factory/374-cr-133-d-613`, checkout `d8ef218b`

## Result

`ReadViews<PgReadStore, StatusProvider<PgStatusStore>>` is a Postgres-backed `Read` for
`dashboard`, `pending` and `status`. Against the `toolaah-test` Postgres, with
`TOOLAAH_REQUIRE_PG=1` (a skip panics), all 20 `pg` tests pass, the 7 new `read::` tests among
them, with no `SKIP pg` (`linux.log`, `windows.log`). Without `TOOLAAH_TEST_DB_URL` the same
tests print `SKIP pg` and pass. `Read::events` stays unserved (`defects.md`).

## Steps run (from the worktree root)

1. `bash evidence/CR-133/run.sh linux 2>&1 | tee evidence/CR-133/linux.log`, and the same with
   label `windows` from the Windows host. The script reads the URL from
   `~/.config/toolaah/test-pg-url` (an untracked file naming the migration owner role) and never
   prints it. It runs:
   - `cargo test --locked -p toolaah-read --features postgres --test pg` with the DB and
     `TOOLAAH_REQUIRE_PG=1`;
   - `cargo test --locked -p toolaah-read --features postgres --lib pg` (the no-leak
     error-mapping tests);
   - `cargo test --locked -p toolaah-read --test status_sse` (the `StatusProvider` tests);
   - `cargo test --locked -p toolaah-read --features postgres` without the DB (`SKIP pg`);
   - `git diff --name-only origin/main...HEAD` (only `crates/toolaah-read/` and
     `evidence/CR-133/`).
2. Red check (not committed): with the bodies of `PgReadStore::dashboard_rows`,
   `PgReadStore::pending_rows` and `PgStatusStore::positions` replaced by `Ok(vec![])`, the DB run
   of the `read::` tests gave:

   ```
   test read::pg_read_dashboard_paging ... FAILED
   test read::pg_read_at_fr_62_a_status_row ... FAILED
   test read::pg_read_at_fr_33_a_dashboard_totals ... FAILED
   test read::pg_read_pending_paging ... FAILED
   test read::pg_read_status_paging ... FAILED
   test read::pg_read_pending_rows ... FAILED
   test read::pg_read_empty_db ... ok
   test result: FAILED. 1 passed; 6 failed; 0 ignored; 0 measured; 13 filtered out; finished in 54.79s
   ```

   The empty-DB test passes on a stub by design. The real bodies were restored before step 1.

## No secret values

No file here holds a connection URL or a password. The DB URL appears only as
`<test-pg-url>`, and `grep -niE "postgres://[^ <]*:[^ <@]*@" evidence/CR-133/*` finds nothing.
