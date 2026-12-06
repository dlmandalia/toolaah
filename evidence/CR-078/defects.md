# CR-078 defects and fix

## Root cause
`crates/toolaah-core-bin/Cargo.toml` has `default = ["postgres"]`, which turns on
`toolaah-outbox/postgres`. Cargo unifies features across the workspace, so `cargo test --workspace
--locked` built `toolaah-outbox` with `postgres` on. The outbox's `raw_sql_constraints` test target
was gated on that same production feature, and its `admin_opts()` panics when
`TOOLAAH_TEST_PG_URL` is unset. The default Linux and Windows CI jobs, and `factory/checks.sh`, run
with no database, so default CI failed as soon as any crate enabled `toolaah-outbox/postgres`
(PR #623 through core-bin, PR #624 through `tests/e2e`).

## Fix
- `toolaah-outbox` gets a test-only feature `pg-tests = ["postgres"]`. The `raw_sql_constraints`,
  `raw_sql_query_escalate` and `pg` targets are `[[test]]` entries with
  `required-features = ["pg-tests"]` and `#![cfg(feature = "pg-tests")]`. Enabling the production
  `postgres` feature from any crate no longer builds them; the production feature is unchanged.
- Require mode: with `pg-tests` on, the harnesses read `TOOLAAH_TEST_PG_URL`, then
  `TOOLAAH_TEST_DB_URL`. Unset/empty, an invalid URL or a failed connect fails the test. Nothing
  prints `SKIP`, and no URL is printed.
- `factory/checks.sh` (CI of record): after `cargo test --workspace --locked`, `_pg_tests` fails if
  `TOOLAAH_TEST_PG_URL` is unset/empty or its host:port does not accept a TCP connection, exports
  `TOOLAAH_TEST_DB_URL` as the same value, then runs
  `cargo test -p toolaah-outbox --locked --features pg-tests`. It never echoes either URL.
- `.github/workflows/ci.yml`: the `rust` matrix job is unchanged; a Linux-only `rust-pg` job runs
  the same suite on a trust-auth `postgres:16` service with a preflight step. Actions billing is
  broken, so a green `rust-pg` run is not required evidence.
- `scaffold::at_nfr_4_a` (AT-NFR-4-a, U0.9) assumed `ci.yml` has exactly one job. Ruling-0108
  narrowed it: it checks the `rust` job (cross-OS matrix, one `steps:`, no `if:`,
  `cargo test --workspace --locked`), requires the jobs to be exactly `rust` and `rust-pg`, and
  checks `rust-pg` is `ubuntu-latest` with no matrix.

## Open items
a. **Other crates' PG tests still skip.** `toolaah-alloc`, `-asks`, `-core-bin`, `-db`, `-delivery`
   and others read only `TOOLAAH_TEST_DB_URL` and skip when it is unset; their `tests/pg` targets
   still build in the default workspace run. Out of scope for CR-078; a follow-up CR can move them
   to `pg-tests` and the URL alias.
b. **`checks.sh` preflight is TCP only.** No `pg_isready`/`psql` is installed on prediator, so the
   preflight checks that the URL's host:port accepts a connection. Auth or database errors then
   fail inside the tests (require mode), so they still fail `checks.sh`.
c. **No Windows PG run.** `windows.log` covers run (a) only, through WSL2 (no Rust toolchain on the
   Windows host); there is no Windows PG job by design.
