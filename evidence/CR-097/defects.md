# CR-097 defects and status

## What was run
- `bash tools/test-all.sh --out evidence/CR-097` with the local throwaway postgres URL exported as
  `TOOLAAH_TEST_PG_URL` and `TOOLAAH_REQUIRE_PG=1` -> `linux.log`, `linux-summary.json`.
- Then `pwsh -NoProfile -File tools/test-all.ps1 -Out evidence/CR-097` with the same environment
  -> `windows.log`, `summary.json`. pwsh is PowerShell 7.6.10 for linux-x64 under WSL2 (see
  "Environment" below).
- `python3 tools/test_cov_hot.py -v` -> `cov-hot-test.log` (5 tests, all `ok`).
- Checkout: the branch head named on each log's `checkout:` line (current main plus this CR's
  `tools/` and `.config/nextest.toml` changes; no product code changed).

No threshold was changed: the coverage gate stays at 80% lines and `tools/cov-hot` at 100% for
every crate in `contracts/hot-paths.toml`. Nothing was un-ignored, skipped or fixed to turn a
step green.

## Step results

| step | linux (`linux-summary.json`) | windows (`summary.json`) |
|---|---|---|
| coverage | fail (31 of 2364 failed) | fail (5 of 2364 failed) |
| pg | fail (9 of 119 failed; 0 skipped-pg lines) | fail (9 of 119 failed; 0 skipped-pg lines) |
| coverage-gate | pass (90.01% lines) | pass (90.25% lines) |
| cov-hot | fail (9 of 11 crates below 100%) | fail (9 of 11 crates below 100%) |
| ui | pass | pass |
| holdout | fail | fail |
| exit | 1 | 1 |

`"pg": "ran"` in both summaries. JUnit: `target/nextest/ci/junit.xml` (default pass) and
`target/nextest/ci/junit-pg.xml` (pg pass) were both written (not committed: `target/`).

## Defects

### D1. `coverage` step red: failing tests on main (both runs)
Failures in the default `cargo llvm-cov nextest --workspace --profile ci` pass. The same 5 fail in
both runs; the linux run, at much higher host load, adds 26 timing and contention failures.

In both runs:
- `toolaah-db::db` `db::at_nfr_8_a`, `db::at_nfr_18_a`, `db::db_errors_typed_zero_writes`:
  `QuorumLost` ("standby vps not streaming in sync with flush lag <= 50 ms").
- `toolaah-core-bin::e2e` `e2e_boot_flow`: extra-billed leg got `QuorumLost` ("standby vps quorum
  lost (cached)") instead of the expected VALIDATION.
- `toolaah-core-bin::e2e` `kinds::idle_workers_claim_rows_inserted_later` (windows) /
  `kinds::ac6_each_worker_claims_only_its_kind` and `kinds::idle_workers_claim_rows_inserted_later`
  (linux): `tuple concurrently updated` (XX000) while applying migrations; parallel test schemas
  race on the shared role grants.

Linux run only (load 20 to 115 on 16 CPUs, shared throwaway postgres):
- `PoolTimedOut`: `toolaah-alloc::pg` (7: `service::pg_service_impact_not_found`,
  `service::pg_service_impact_over_128_free_bars_is_ok`, `service::pg_service_commit`,
  `reallot::pg_reallot_snapshot_happy`, `reallot::pg_reallot_cap_129_free_with_kept`,
  `reallot::pg_reallot_cap_kept_over_limit_offers_no_free`, `reallot::pg_reallot_snapshot_not_found`),
  `toolaah-core-bin::holding_pg` (2: `holding_pg_claims_only_holding`,
  `holding_pg_in_progress_sends_once`), `toolaah-do::pg` (13: `cr082::*` x11, `cr086::cr086_ac5_never_picked_from_history`,
  `cr087::cr107_missing_rate_warns_no_block`).
- `tuple concurrently updated` applying `contracts/sql/0014_grants_roles.sql`:
  `toolaah-commodity::pg` `pg::loaded_snapshot_resolves_base_unit`.
- `StatementTimeout` unwrapped: `toolaah-read::pg` `timeout::pg_statement_timeout_is_57014_and_3007`.
- `toolaah-core-bin::pg_boot` `pg_boot` hung at 0% CPU for over 25 minutes; I sent the test
  process SIGTERM by hand at 2026-12-08T23:35:36Z so the run could go on, and nextest recorded it as
  `SIGTERM`. The ci profile has no slow-test timeout, so a hung test holds the run.

Threshold kept: no test was skipped, un-ignored or changed. Owner: the crates above (not CR-097).

### D2. `pg` step red: `cr_070_kind_claim` fails on the pg pass (both runs)
All 9 `toolaah-e2e` `cr_070_kind_claim::tests::cr070_h10..h18` tests fail in 0.2 s with
`copy outbox into cr070_h…: error returned from database: relation "outbox" does not exist`
(`tests/e2e/cr_070_kind_claim/db.rs:98`). The test copies `outbox` from the database's default
schema, which the throwaway database does not have. The other 110 pg-pass tests passed, including
`delivery_net_g7::remainder::g61_2_remainder_full_1e6` (3608 s linux, about 2800 s windows under
coverage). No test printed `SKIP pg` in either pass, so `TOOLAAH_REQUIRE_PG=1` itself is satisfied.
Threshold kept. Owner: CR-070 tests (`tests/**`, protected; not CR-097).

### D3. `cov-hot` step red: 9 of 11 hot-path crates below 100% lines
Threshold kept at 100% (`--min 100`). Figures from the merged lcov (default pass plus pg pass):

| hot path | crate | linux % | windows % |
|---|---|---|---|
| WA parser | toolaah-wa-parse | 87.63 | 87.63 |
| claim / idempotency | toolaah-idem | 76.51 | 77.14 |
| allocator | toolaah-alloc-engine | 99.37 | 99.37 |
| allocator | toolaah-alloc | 96.02 | 96.11 |
| DO/PF numbers | toolaah-docs | 96.24 | 96.24 |
| DO/PF numbers | toolaah-do | 92.48 | 93.24 |
| money / tax | toolaah-types (`contracts/types/src/`) | 96.43 | 96.43 |
| money / tax | toolaah-pricing | 98.89 | 98.89 |
| ledger | toolaah-ledger | 99.08 | 99.08 |

`toolaah-tax` and `toolaah-recon` are at 100.00%. The linux figures for `toolaah-idem`,
`toolaah-alloc` and `toolaah-do` are a little lower because more of their pg tests failed there
(D1). Owner: each crate's owner (raising coverage is out of scope for CR-097).

### D4. `holdout` step red: no hidden-gate host config
`factory/bin/hidden-gate` printed `hidden-gate.conf is missing or unreadable (see
factory/hidden-gate.md)` and exited 1 in both runs. `$HOME/.config/toolaah/hidden-gate.conf` does
not exist on this host; builders have no holdout access (ADR-009), so it was not created. The step
fails closed as designed. Owner: human-land (CR-096 item b: write the host config).

### Overall coverage
Not a defect: 90.01% (linux) and 90.25% (windows) lines, above the kept 80% gate.

### Deviations from 07-test-plan.md section 4 (by design, also in `tools/README.md`)
No docker compose step, no HTML report, holdout JUnit under `$TMPDIR` (hidden-gate refuses JUnit
inside the worktree), and coverage as two `--no-report` passes merged by `cargo llvm-cov report`.

## Environment
- `~/.local/bin/pwsh` on this host is a wrapper for the Windows `pwsh.exe`
  (`C:\toolaah-kitchen\tools\pwsh7`). Started from WSL it printed nothing for 90 s and was
  stopped, and the WSL toolchain (cargo, cargo-llvm-cov, python3, npm) is not on the Windows
  side. The PowerShell run therefore used the official PowerShell 7.6.10 linux-x64 tarball
  (sha256 `e261cabc…e10d`, matching the release `hashes.sha256` already in
  `C:\toolaah-kitchen\tools\_pwsh-dl`), unpacked to a temp dir and put first on `PATH` for the run.
  Nothing on the host was installed or replaced.
- The host was under heavy load during both runs (1-min load 20 to 115 on 16 logical CPUs, other
  factory jobs building and testing against the same throwaway postgres). Several of the failures
  below are timing or contention failures, not logic failures; an earlier, killed trial run of the
  default pass at lower load had 5 failures instead of 31.
