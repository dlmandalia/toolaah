# CR-217 evidence: CI environment (history depth, Windows dead code, ui-fidelity start, commit timestamps)

Local runs are on the WSL2 host (Ubuntu 24.04 on Windows, kernel `6.6.87.2-microsoft-standard-WSL2`),
from the job worktree on branch `factory/467-cr-217-ci-environment`. Windows proof for the
`fakes.rs` gates comes from the CI `rust (windows-latest)` clippy step, with a local cross clippy
for `x86_64-pc-windows-gnu` as a cross-check. The throwaway PG16 for `gate_close_20` is
`cr217-pg16-<pid>` on a free loopback port picked at run time, started with
`-c track_commit_timestamp=on` and removed on exit. No other container is touched.

| Log | Command | What it proves |
|---|---|---|
| `checks.log` | `git clone --branch factory/467-cr-217-ci-environment /mnt/c/toolaah /tmp/cr217-clean`, then `bash /mnt/c/toolaah/factory/checks.sh` there | The full local factory checks on the branch at `c6ea78af`, from a clean clone with no untracked files: `toolaah checks passed`, `exit=0`. |
| `ui-tests-linux.log` | `cargo clippy -p toolaah-api --all-targets --locked -- -D warnings` then `cargo test -p toolaah-api --locked --test ui` | Linux clippy is clean with the `#[cfg(unix)]` gates, and `traversal::ui_symlink_outside_root_is_404 ... ok` still runs (16 passed). |
| `ui-clippy-windows-cross.log` | `CARGO_TARGET_DIR=/tmp/cr217-win cargo clippy -p toolaah-api --all-targets --locked --target x86_64-pc-windows-gnu -- -D warnings` | With `cfg(unix)` false, there is no dead `base()` and no unused `Path` import (exit 0). |
| `gate_close_20.log` | `bash evidence/CR-217/run-gate-close-20.sh` (runs `cargo test -p toolaah-outbox --locked --features pg-tests --test m21_handoff_bench -- --include-ignored`) | `SHOW track_commit_timestamp -> on` and `bench::gate_close_20 ... ok` (6 passed) against PG16 with the setting on. |
| `ci-rust-ubuntu.log` | `gh api repos/dlmandalia/toolaah/actions/jobs/163988400739/logs > job.log; grep -E "$pat" job.log` | `s06_diff_scope ... ok` with `fetch-depth: 0`. |
| `ci-rust-windows.log` | `gh api repos/dlmandalia/toolaah/actions/jobs/163988400850/logs > job.log; grep -E "$pat" job.log`, then the same for jobs 163996711071 and 164030104873 (head `4eb7ce6c`) | Clippy passes. The later `cargo test` failures (`commit_lock_lint` on CRLF, then `pending_delivery_route_body_cap_is_413`) are not CR-217 items; they are tracked in #1016 under the ADR-052 addendum (see `ci-checks.md`). |
| `ci-rust-pg.log` | `gh api repos/dlmandalia/toolaah/actions/jobs/163988400733/logs > job.log; grep -E "$pat" job.log` | Unchanged job, passes. `lapse::pg_expire_leases_limit_and_skip_locked ... ok`. |
| `ci-rust-pg-all.log` | `gh api repos/dlmandalia/toolaah/actions/jobs/163988400387/logs > job.log; grep -E "$pat" job.log`, then the same for job 163996711158 | The new step prints `track_commit_timestamp=on`. `bench::gate_close_20`, `bench::t5_t6`, `bench::t6_release` and `lapse::...` are `ok`, and `toolaah-outbox` leaves the failed-crates list. |
| `ci-factory-checks.log` | `gh api repos/dlmandalia/toolaah/actions/jobs/163988399387/logs > job.log; grep -E "$pat" job.log`, then `grep -E "$pat|QuorumLost"` on job 164198192750 (`9a260e69`) | `s06_diff_scope ... ok`. Without PostgreSQL the job stops at the checks.sh pg-tests preflight. With the ADR-052 postgres:16 service it fails earlier in `cargo test --workspace` on `toolaah-core-bin` `app_deps` (`QuorumLost`, no sync standby `vps`). |
| `ci-ui-fidelity.log` | `gh api repos/dlmandalia/toolaah/actions/jobs/163988399585/logs > job.log; grep -E "$pat" job.log`, then the same for job 164198193269 (`9a260e69`) | `app up after 2s` from `vite preview`. The gate runs and fails on `#loginForm` (a real UI difference, split into #1017). |

For the `ci-*.log` rows, `$pat` is the pattern below; each file has one `###` section per job, headed with its run and commit.

```
s06_diff_scope|missing from this clone|never used|unused import|track_commit_timestamp|gate_close_20|bench::t6_release|bench::t5_t6|lapse::pg_expire_leases_limit_and_skip_locked|FAILED|panicked|failed crates|##\[error\]|app up after|did not open|Missing script|TimeoutError|locator|pg-tests:|fixture anchor|left:|right:|Process completed
```

`run-gate-close-20.sh` is the script behind `gate_close_20.log`. `ci-checks.md` has the six-check
table (PR against main) and the timing-bench results.
