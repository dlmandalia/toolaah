# CR-079 defects and status

## What was built
- `factory/checks.sh` gets a require-mode step for the `toolaah-outbox` PostgreSQL tests (closes
  open item b in `evidence/CR-078/defects.md`). Inside `if [[ -f Cargo.toml ]]`, right after the
  workspace `cargo test` in both branches, it calls `_pg_tests_preflight` and then
  `_nfr_or_shared cargo test -p toolaah-outbox --locked --features pg-tests` (without `--locked`
  when there is no `Cargo.lock`).
- `_pg_tests_preflight` resolves the URL from `$HOME/.config/toolaah/test-pg-url` if readable (CR
  and LF removed), else `TOOLAAH_TEST_PG_URL`, else `TOOLAAH_TEST_DB_URL`. Unset or empty fails
  with `pg-tests: TOOLAAH_TEST_PG_URL (and TOOLAAH_TEST_DB_URL) is unset or empty`. It takes
  host:port from the URL (scheme, userinfo up to the last `@`, path and query stripped; port 5432
  by default) and probes it with `timeout 5` and bash `/dev/tcp`; no connection fails with
  `pg-tests: PostgreSQL at TOOLAAH_TEST_PG_URL is unreachable`. There is no skip path. Only then
  does it export `TOOLAAH_TEST_PG_URL` and `TOOLAAH_TEST_DB_URL` with the resolved value, so the
  workspace `cargo test` never sees an exported value it did not inherit. The URL is never printed
  and only host and port go to the probe.
- `evidence/CR-079/run.sh` runs the branch's `factory/checks.sh` three times: (b) unset, (c)
  unreachable and (a) green on a throwaway trust-auth `postgres:16`. `HOME` points at an empty temp
  dir so the URL file is not read; every URL is logged as `<redacted>`. `linux.log` and
  `windows.log` (WSL2 from PowerShell) hold the runs.

## Protected path (gate fails by design)
`factory/checks.sh` matches `protected_paths` (`factory/**`) in `factory/config.json`. The factory
gate runs main's `checks.sh` and fails any branch that modifies a protected file, so the gate
fails this branch. That failure is expected and is the only one: the new step fails closed when the
URL is unset or unreachable and is green against a reachable `postgres:16` (see `linux.log`). No
workaround is in this branch (`factory/bin/gate` and `factory/config.json` are unchanged).

## Landing
A human (Lakshmana) reviews this PR and lands the `factory/checks.sh` diff on main. The job stays
at needs-human until then.

## Evidence script fixes (found while producing the logs)
- (b)/(c) looked for `Running tests/(pg|raw_sql_)` in the whole `checks.sh` output, but other
  crates' `tests/pg` targets run in the workspace `cargo test`, so `run.sh` reported FAILED although
  both runs failed closed correctly. The checks now look only at the output from the first
  `pg-tests:` line on.
- The default ports were 58260/58261, inside the Linux ephemeral range (32768-60999). Under load
  from other jobs `docker run -p 127.0.0.1:58260:5432` failed with `address already in use` (an
  outbound socket held the port). The defaults are now 61260/61261.

## Open items
a. The factory host needs a reachable PostgreSQL 16 superuser URL in
   `$HOME/.config/toolaah/test-pg-url` (or in `TOOLAAH_TEST_PG_URL` / `TOOLAAH_TEST_DB_URL`) once
   this lands; otherwise every gate run fails closed after the workspace tests.
b. CR-078 open item a (other crates' DB tests read only `TOOLAAH_TEST_DB_URL` and skip when it is
   unset) is unchanged and out of scope.
