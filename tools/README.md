# tools

Helper scripts. `codegen/` and `ui-fidelity/` have their own docs; this file covers the CR-097
test runner.

## test-all

Full test run from `07-test-plan.md` section 4, in two twins that do the same thing:

```bash
bash tools/test-all.sh [--out <dir>] [--job-id <id>]
pwsh -NoProfile -File tools/test-all.ps1 [-Out <dir>] [-JobId <id>]
```

- `--out` / `-Out`: where the log and `summary.json` go. Default `target/test-all`.
- `--job-id` / `-JobId`: job id for the holdout helper. Default `$FACTORY_JOB_ID`, else `test-all`.

Both run from the repo root wherever they are called from. The bash script writes
`<out>/linux.log`, the PowerShell script `<out>/windows.log` (it is a real twin, not a wrapper;
under WSL2 it runs with `pwsh`). Each log starts with run, UTC date, OS, toolchain and checkout
lines and holds all step output.

### Steps

1. `coverage`: `cargo llvm-cov nextest --workspace --profile ci --no-report` (after
   `cargo llvm-cov clean --workspace`). JUnit: `target/nextest/ci/junit.xml`.
2. `pg`: only when a postgres URL is set. `cargo llvm-cov nextest --workspace --profile ci
   --no-report --features toolaah-outbox/pg-tests --run-ignored only -E <pg_filter>`. JUnit:
   `target/nextest/ci/junit-pg.xml` (the default pass's `junit.xml` is kept).
3. `coverage-gate`: `cargo llvm-cov report --lcov --output-path target/llvm-cov/lcov.info
   --fail-under-lines 80`, over both passes.
4. `cov-hot`: `tools/cov-hot --lcov target/llvm-cov/lcov.info --min 100`.
5. `ui`: `npm ci --prefer-offline` then `npm test` in `toolaah-ui/`.
6. `holdout`: `factory/bin/hidden-gate <repo root> <job-id>` (CR-096). A missing or
   non-executable helper fails the step.
7. `summary`: `<out>/summary.json` (`run`, `commit`, `steps`, `line_coverage_percent`,
   `hot_paths_below`, `pg`, `exit`) and a short table.

Every step runs even after an earlier one failed; a step whose input is missing (for example
`cov-hot` without an lcov file) is `fail`. Exit code: 0 only if no step is `fail`.

### Environment

- `TOOLAAH_TEST_PG_URL`, else `TOOLAAH_TEST_DB_URL`: postgres URL for the pg tests. When set, both
  variables are exported with that value for both passes. The URL is never printed: captured
  output, the log and `summary.json` show it (and its password) as `<pg-url>`.
- `TOOLAAH_REQUIRE_PG=1`: the `pg` step fails when no URL is set (`"pg": "required-missing"`) or
  when any test in either pass prints `SKIP pg`. Without it, no URL means `pg` is `skipped`.
  The scripts only read this variable (the CR-092 helper is not part of them).
- `FACTORY_JOB_ID`: default job id for the holdout step.

### Prerequisites

`cargo-nextest`, `cargo-llvm-cov`, the `llvm-tools-preview` rustup component, `python3` (3.11+,
for `tomllib`), node/npm, `pwsh` for the twin, and the hidden-gate host config
(`$HOME/.config/toolaah/hidden-gate.conf`) described in `factory/hidden-gate.md`.

### Config inputs

- `tools/test-all.toml`: `pg_filter`, the nextest filterset for the pg pass. It selects the
  `#[ignore]`d tests whose reason is `needs PostgreSQL: set TOOLAAH_TEST_PG_URL ...`,
  `needs TOOLAAH_TEST_PG_URL` or `needs TOOLAAH_TEST_DB_URL`, and no compose-stack, `D:` or
  `CR-073` ignored test.
- `contracts/hot-paths.toml`: the hot-path crates that `tools/cov-hot` holds to 100% lines.

### Deviations from 07-test-plan.md section 4

- No docker compose step and no compose-stack tests.
- No HTML report (`cargo llvm-cov report --html`).
- Holdout JUnit stays where `factory/bin/hidden-gate` writes it, under `$TMPDIR`, not
  `target/holdout/junit.xml`: the helper refuses JUnit inside the worktree.
- Coverage is two `--no-report` passes (default set, then the ignored postgres-only tests) merged
  by `cargo llvm-cov report`, instead of one `cargo llvm-cov nextest --fail-under-lines 80`.

## cov-hot

```bash
tools/cov-hot --lcov <file> --min <percent> [--config contracts/hot-paths.toml]
```

Maps each crate in each `[[hot_path]]` to its source dir via `cargo metadata --no-deps` and sums
lcov `LF`/`LH` under it. Prints `<hot path>\t<crate>\t<percent>\tok|BELOW` per crate. Exit 1 when a
crate is below `--min`, not in the workspace, or has no lcov records (0%); exit 2 on bad usage or
an unreadable lcov or config file. Tests: `python3 tools/test_cov_hot.py -v`.
