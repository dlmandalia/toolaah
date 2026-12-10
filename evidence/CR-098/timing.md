# CR-098 timing of `rust-pg-all`

Measured locally with `evidence/CR-098/run_job.py` (the job's own `run:` steps) against a fresh
`postgres:16` container, on WSL2 Ubuntu (16 logical CPUs, 31 GB RAM in WSL). Seconds are the
`##[step-end]` lines; the 1-min load is the log's `start` line. Other factory jobs shared the
machine, so the load varied during each run.

| Run | Log | Build state | 1-min load at start | Lint self-test | Lint | Per-crate tests | Wall (start to end) |
|---|---|---|---|---|---|---|---|
| warm | `green.log` | every test binary already built | 1.72 | 0 s | 1 s | 895 s | 14 min 58 s |
| cold for the workspace crates | `red-failing-test.log` | scratch tree at a new path: every workspace crate rebuilt, third-party deps cached | 3.09 | 0 s | 1 s | 1488 s (exit 1 at the planted test, all 16 crates run) | 24 min 50 s |

A fully cold build (no cached dependencies) was not measured. Round 1's partial cold run compiled
toolaah-core-bin's test targets in 12 min 35 s at a load of 5.24 (round-1 notes), and an earlier
run after the `lib.rs` change, at a load of 7.68 that rose above 20, took 2979 s for the test step.

The toolaah-read `delivery_net_g7::remainder::g61_2_remainder_full_1e6` test alone runs for
several minutes (libtest's "has been running for over 60 seconds" line appears in every run).

GitHub Actions duration of `rust-pg-all` on the PR: see build.md (the PR's CI run is after this
file's commit).
