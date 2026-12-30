# CR-208 evidence: `sheet_import` (issue #972, ADR-052)

## What was run

- `bash evidence/CR-208/run.sh 2>&1 | tee evidence/CR-208/linux.log` on Linux (WSL2 Ubuntu 24.04).
  The script starts one trust-auth `postgres:16` container `cr208-pg16-<pid>` on
  `127.0.0.1:58208` and removes it on every exit path. It names no other container.
  1. `cargo test -p toolaah-sheet --locked --features postgres` with `TOOLAAH_TEST_DB_URL` on that
     container and `TOOLAAH_REQUIRE_PG=1`. That includes the seven PG16 tests in
     `crates/toolaah-sheet/tests/sheet_import/` (each in its own schema with every
     `contracts/sql/*.sql` applied, `0232` included) and all the crate's unit tests.
  2. One CLI pass in a separate database `cr208_cli`: every migration applied as `postgres`, then
     `sheet_import` as `toolaah_app` through a temporary `site.toml` (`site = "test"`,
     `sync_mode = "single_node"`) and a temporary password file, on the fixtures in
     `crates/toolaah-sheet/tests/fixtures/sheet_import/`. The pass runs a dry run
     (`ops/sheet/dry-run.sh`), an apply and a second apply (`ops/sheet/import.sh`). Then two guard
     checks: `dry-run.sh ... --apply`, and `import.sh` on a `site = "pc"` config without
     `--confirm-prod`.
- `windows.log`: from the Windows host (`powershell.exe`). The native `cargo.exe` cannot link here
  because there is no Visual C++ linker (`link.exe`). So the log has the same crate test command run
  in WSL2, launched from the Windows host (WSL2 counts as the Windows host, `CLAUDE.md`). No
  `TOOLAAH_TEST_DB_URL` is set there, so the PG tests skip: each returns after its SKIP line,
  which cargo does not show for a passing test.

## Results

| Check | Result |
|---|---|
| `toolaah-sheet` tests with `--features postgres`, PG16, `TOOLAAH_REQUIRE_PG=1` | all pass, the 7 `sheet_import` PG tests included (`linux.log`) |
| CLI dry run | exit 0, `committed = false`, `result = "ok"`, no table count changed |
| CLI apply | exit 0, `committed = true`; 3 parties, 3 contacts, 2 vaults, 3 trades, 3 events, 15 import keys, 2 notes, `party_send_switch` 0 |
| CLI second apply | exit 0, `committed = true`, `created = 0`, every row `skipped`, no table count changed |
| `dry-run.sh ... --apply` | exit 2, before cargo runs |
| `import.sh` on `site = "pc"` without `--confirm-prod` | exit 2, nothing written |
| password in a report | none (the script greps the six report files) |
| `docker ps -a --filter name=cr208-pg16-` afterwards | 0 containers |
| Windows host (`windows.log`) | same crate tests pass; PG tests skip |

The three CLI reports are saved here: `cli-dry-run`, `cli-apply-1` and `cli-apply-2` (`.md`
and `.json`).

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Clean run: a dry run with no rejected rows and matching totals, or an apply that committed. |
| 2 | Usage, config, password-file or input I/O error, or a production apply without `--confirm-prod`. |
| 3 | Database unreachable, or a database error. |
| 4 | One or more rows rejected. Nothing was committed. |
| 5 | A reconciliation mismatch. Nothing was committed. |

## Notes

- No sheet-format ambiguity came up during the build, so there is no `defects.md`.
- The fixtures are synthetic: `Example ...` names and `9198000000xx` numbers only.
