# CR-098 evidence

`.github/workflows/ci.yml` gets a Linux job `rust-pg-all`: a `postgres:16` service, the `rust-pg`
env pair plus `TOOLAAH_REQUIRE_PG: "1"`, the `rust-pg` preflight, the `skip_means_fail` lint
self-test, the lint (`tools/skip-lint/`), then `cargo test --locked -p <crate> --features <f> --
--include-ignored <exclusions>` for every workspace crate with a `postgres` feature. The excluded
tests are in `defects.md`.

`scaffold::at_nfr_4_a` (`crates/toolaah-core-bin/src/lib.rs`) now allows `rust-pg-all` next to
`rust` and `rust-pg`, and checks that it is `ubuntu-latest` with no `matrix:` key. This is the one
`crates/**` edit, allowed by the feedback-1 ruling (the CR-078 / ruling-0108 precedent).

## How the logs were made

- `run_job.py` reads `.github/workflows/ci.yml`, sets the `rust-pg-all` job's `env:` and runs each
  `run:` step with `bash --noprofile --norc -e`, the Actions default shell, from the repo root. So
  the commands are the workflow's own, not retyped. `--omit VAR` drops one env var, `--root DIR`
  runs another tree, `--only NAME` picks steps. It prints step names, exit codes and seconds, never
  the env values.
- Throwaway PG16, a fresh container per run: `docker create --name cr098-pg
  -e POSTGRES_HOST_AUTH_METHOD=trust -p 127.0.0.1:5432:5432 postgres:16` then `docker start`. It is
  a single primary with the default `max_connections`; no pool exhaustion was seen, so no
  `ALTER SYSTEM` step was added. The host has no `pg_isready`, so the preflight's `pg_isready` was a
  shim on `PATH`: `docker run --rm --network host postgres:16 pg_isready "$@"` (on GitHub the runner
  image has it).
- Host: WSL2 Ubuntu on the Windows 11 PC (16 logical CPUs), toolchain from `rust-toolchain.toml`
  (1.100.0), `CARGO_TARGET_DIR` per job. The 1-min load is on each log's `start` line.

| File | What | Result |
|---|---|---|
| `green.log` | `python3 evidence/CR-098/run_job.py` at f8cf230a (origin/main 427c4c87 merged, round 3; `Compiling` lines dropped) | exit 0; every step exit 0; 16 crates, 151 `test result: ok`, 0 `FAILED`, 1861 tests passed, 0 ignored, CR-116 `wire_invoice` included; the only `SKIP` text is the lint's "no raw SKIP print" line. Round 2's run at 9a2428b9 was also exit 0 (1845 passed) |
| `red-failing-test.log` | the same, `--root` a scratch tree (`git archive 9a2428b9`) with `crates/toolaah-alloc/tests/pg/commit.rs:118` changed `600_000` to `600_001` | exit 1: the test step fails at `commit::pg_commit_snapshot_happy` (commit.rs:115, `54 passed; 1 failed`), still runs all 16 crates, ends `failed crates: toolaah-alloc` |
| `red-no-url.log` | run 1: `run_job.py --omit TOOLAAH_TEST_PG_URL`; run 2: `env -u TOOLAAH_TEST_PG_URL -u TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG=1 cargo test --locked -p toolaah-alloc --features postgres` | run 1 exit 1 at the preflight ("TOOLAAH_TEST_PG_URL is unset or empty"), before the lint and tests; run 2 exit 101, 55 tests panic with `TOOLAAH_REQUIRE_PG=1: a pg test may not skip: ...` |
| `lint-selftest.log` | `python3 tools/skip-lint/test_skip_lint.py -v` (rerun at f8cf230a) | 7 tests ok, exit 0 |
| `lint-green.log` | `python3 tools/skip-lint/skip_lint.py` (rerun at f8cf230a) from the repo root, then from `/tmp` with the repo root as argument | both exit 0, 565 files |
| `lint-red.log` | `skip_lint.py <scratch>` on `git archive HEAD crates` with `println!("SKIP pg: x"); return;` planted at `crates/toolaah-alloc/tests/pg/commit.rs:26` | exit 1, prints `crates/toolaah-alloc/tests/pg/commit.rs:26: skip_means_fail: ...` |
| `at-nfr-4-a.log` | `cargo test --locked -p toolaah-core-bin --lib scaffold::at_nfr_4_a` (rerun at f8cf230a) | 1 passed, exit 0 |
| `checks.log` | `bash /mnt/c/toolaah/factory/checks.sh` in the job worktree at f8cf230a (`Compiling`/`Checking` lines dropped) | exit 0, ends `toolaah checks passed`; 273 `test result: ok`, 0 `FAILED`, `scaffold::at_nfr_4_a ... ok` |
| `timing.md` | wall times of the job's steps | warm 895 s for the test step (round 2), 1946 s under a 1-min load up to 41 (round 3) |
| `defects.md` | every excluded test with its failure and owner | 35 tests, all in toolaah-core-bin |

No log contains a postgres URL: `grep -rE 'postgres://[^ ]*@' evidence/CR-098/` finds nothing.

## Crates the job found

`cargo metadata --format-version 1 --no-deps --locked`, members with a `postgres` feature (16), in
the order the job ran them (`green.log`, the `===` lines):

toolaah-alloc, toolaah-asks, toolaah-commodity, toolaah-core-bin, toolaah-delivery, toolaah-do,
toolaah-docs, toolaah-excess, toolaah-idem (`pg-tests`), toolaah-notes, toolaah-trade,
toolaah-outbox (`pg-tests`), toolaah-party, toolaah-read, toolaah-stock, toolaah-vault. The others
ran with `--features postgres`.

## How the exclusion list was found

1. A full run of the job's commands with only the four CR-092 exclusions: every crate green except
   toolaah-core-bin, which stopped at `env_guard_feature_matrix` (cargo stops a crate at the first
   failing test binary).
2. A discovery run of toolaah-core-bin alone with the same command plus `--no-fail-fast` and
   `env_guard_feature_matrix` skipped, so every core-bin binary ran: 30 failing tests in `e2e`,
   `wire_admin`, `wire_docs`, `wire_read`, `wire_stock_alloc`, `wire_trades` and `wire_wa`. The 29
   `#[ignore]` ones were added by exact name with the owner their failure shows. The thirtieth,
   `e2e` `kinds::ac6_each_worker_claims_only_its_kind`, failed there on a role-creation race that
   the job order avoids (`defects.md`), so it was not added at this point.
3. A full run: core-bin then failed only at `e2e` `kinds::ac6_each_worker_claims_only_its_kind`
   (U2.00q defect 7); it was added too.
4. The full run in `green.log`: exit 0.

Each name was checked against `cargo test -p toolaah-core-bin --features postgres -- --list
--include-ignored`; only `at_fr_22_a` matches a second test (see `defects.md`).
