# CR-223: outbox M21 benches over their p99 caps in rust-pg-all

Issue #1018. Target: `crates/toolaah-outbox/tests/m21_handoff_bench` (CR-194). Benches
`bench::t5_t6` (cap 50 ms), `bench::t6_release` (cap 55 ms), `bench::gate_close_20` (cap 100 ms).

**Root cause (all three):** overlap with the other tests of the same binary. `rust-pg-all` runs the
target with libtest's default threads, so on a 4-vCPU runner 4 of the 6 tests start together (the
3 benches and `lock_order_forward_contention`), and the other lock-order tests' `CREATE DATABASE`,
migrations and `DROP DATABASE … WITH (FORCE)` land inside the benches' timed loops. Each bench
alone, or the target under `--test-threads=1`, stays at p99 <= 15 ms. It is not a slowdown in the
outbox path and not pool warm-up.

**Fix:** `harness::run` holds a static `SERIAL: tokio::sync::Mutex<()>` (the repo pattern of
`toolaah-read/tests/pending_delivery_g7/harness.rs` and `toolaah-core-bin/tests/*.rs`) from
`CREATE DATABASE` to the `DROP`, plus a `RUNNING` flag that fails any test that finds another test
inside `run`. No timed span, cap, count, percentile method, `#[ignore]` or assertion changed, and
no product code changed.

## Environment

| | |
|---|---|
| Host | Windows 11, WSL2 `Linux 6.6.87.2-microsoft-standard-WSL2 x86_64`, Ubuntu 24.04.4 LTS |
| CPU | Intel Core i7-10870H, 16 logical CPUs; every run pinned to CPUs `0-3` (4, as `ubuntu-latest`) for both the test process (`taskset -c 0-3`) and the server (`docker run --cpuset-cpus 0-3`), which share the 4 CPUs as the service container does on the hosted runner |
| Rust | `rustc 1.100.0 (0ef1bc386 2026-11-09)`, debug (test) profile |
| PostgreSQL | `postgres:16` image, `PostgreSQL 16.16 (Debian 16.16-1.pgdg13+1)`, `-c track_commit_timestamp=on`, trust auth, throwaway container `cr223-pg16-<pid>` on `127.0.0.1:58223` |
| Commit | before: `0d9ef664` (origin/main, unchanged code); after: this branch (harness change only) |

The host also ran other jobs (1-min load 3-5 of 16 CPUs, logged at the top of each run log), so
single outliers appear in every condition. The comparisons below are between conditions run back to
back on the same host.

## Commands

`evidence/CR-223/run.sh` (modelled on `evidence/CR-194/run.sh`) starts the container, then runs
`taskset -c 0-3 cargo test --locked -p toolaah-outbox --features pg-tests --test m21_handoff_bench
-- --include-ignored --nocapture <args>` `CR223_RUNS` times (default 3), stamps every output line
with the wall clock, writes `logs/<label>-<n>.log`, appends each `CR194-RESULT` to `results.tsv`,
and removes only its own container on every exit path (`trap … EXIT`).

| Label | Code | Command |
|---|---|---|
| `before-ci` | origin/main | `CR223_LABEL=before-ci bash evidence/CR-223/run.sh` (the CI invocation: default threads) |
| `before-serial` | origin/main | `CR223_LABEL=before-serial bash evidence/CR-223/run.sh --test-threads=1` |
| `diag-ci` | origin/main + `diag.patch` | as `before-ci`; `diag.patch` only adds `println!`s: one `CR223-SAMPLE <bench> <i> <ms> <wall>` per timed sample and `CR223-PHASE` stamps for each test's create / migrations-done / timed-loop-start / drop-start / drop-done |
| `iso-<bench>-alone` | origin/main | `… run.sh --exact bench::<bench>` (default threads, the one bench) |
| `iso-3benches` | origin/main | `… run.sh --exact bench::t5_t6 bench::t6_release bench::gate_close_20` |
| `iso-<bench>-lockorder` | origin/main | `… run.sh --exact bench::<bench> lock_order::lock_order_forward_pg_locks lock_order::lock_order_forward_contention lock_order::lock_order_inverted` |
| `guard-check-no-serial` | branch with the `SERIAL.lock()` line removed | `CR223_RUNS=1 … run.sh` (regression check of the guard) |
| `after-ci` | this branch | `CR223_LABEL=after-ci bash evidence/CR-223/run.sh` |
| `after-serial` | this branch | `CR223_LABEL=after-serial bash evidence/CR-223/run.sh --test-threads=1` |

`python3 -I evidence/CR-223/analyze.py evidence/CR-223/logs/diag-ci-*.log` lines the diag samples
up with the other tests' windows; its output is `analyze-diag-ci.txt`.

## Before and after, per bench

All numbers are from `results.tsv`, which is parsed from the `CR194-RESULT` lines of
`logs/<label>-<n>.log`. `pass` is the bench's own verdict (p99 <= cap and 0 failures).

#### t5_t6 (cap 50 ms)

| Condition | Run | p50_ms | p95_ms | p99_ms | max_ms | failures | pass |
|---|---|---|---|---|---|---|---|
| before-ci | 1 | 12.01 | 19.43 | 25.33 | 225.02 | 0 | true |
| before-ci | 2 | 12.12 | 21.87 | 25.17 | 27.83 | 0 | true |
| before-ci | 3 | 12.11 | 19.78 | 25.40 | 270.49 | 0 | true |
| diag-ci | 1 | 17.22 | 49.46 | **66.21** | 83.65 | 0 | **false** |
| diag-ci | 2 | 11.63 | 20.48 | 28.48 | 194.11 | 0 | true |
| diag-ci | 3 | 13.39 | 23.52 | 28.22 | 41.82 | 0 | true |
| before-serial | 1 | 5.34 | 6.97 | 7.65 | 7.83 | 0 | true |
| before-serial | 2 | 5.62 | 7.90 | 8.31 | 15.39 | 0 | true |
| before-serial | 3 | 6.09 | 7.92 | 8.70 | 10.53 | 0 | true |
| iso-t5_t6-alone | 1 | 4.99 | 7.05 | 8.73 | 12.77 | 0 | true |
| iso-t5_t6-alone | 2 | 4.85 | 6.03 | 6.69 | 7.81 | 0 | true |
| iso-t5_t6-alone | 3 | 5.03 | 6.48 | 7.46 | 8.08 | 0 | true |
| iso-3benches | 1 | 10.84 | 18.47 | 22.98 | 23.80 | 0 | true |
| iso-3benches | 2 | 13.29 | 20.52 | 24.22 | 38.45 | 0 | true |
| iso-3benches | 3 | 13.27 | 20.82 | 30.12 | 57.55 | 0 | true |
| iso-t5_t6-lockorder | 1 | 6.04 | 8.37 | 9.57 | 9.89 | 0 | true |
| iso-t5_t6-lockorder | 2 | 6.07 | 7.97 | 8.93 | 17.68 | 0 | true |
| iso-t5_t6-lockorder | 3 | 6.72 | 9.53 | 10.93 | 13.24 | 0 | true |
| **after-ci** | 1 | 5.29 | 6.59 | 7.96 | 90.76 | 0 | true |
| **after-ci** | 2 | 5.76 | 7.20 | 8.08 | 8.43 | 0 | true |
| **after-ci** | 3 | 5.16 | 5.88 | 6.68 | 8.04 | 0 | true |
| after-serial | 1 | 4.70 | 5.33 | 5.56 | 5.74 | 0 | true |
| after-serial | 2 | 5.22 | 6.08 | 6.40 | 6.48 | 0 | true |
| after-serial | 3 | 5.34 | 5.84 | 6.13 | 6.38 | 0 | true |

#### t6_release (cap 55 ms)

| Condition | Run | p50_ms | p95_ms | p99_ms | max_ms | failures | pass |
|---|---|---|---|---|---|---|---|
| before-ci | 1 | 10.72 | 19.25 | 21.63 | 134.04 | 0 | true |
| before-ci | 2 | 11.86 | 20.41 | 23.98 | 26.98 | 0 | true |
| before-ci | 3 | 11.28 | 20.67 | 22.31 | 75.34 | 0 | true |
| diag-ci | 1 | 20.37 | 47.57 | **59.25** | 97.76 | 0 | **false** |
| diag-ci | 2 | 11.94 | 20.36 | 32.03 | 192.95 | 0 | true |
| diag-ci | 3 | 13.32 | 22.49 | 25.97 | 26.25 | 0 | true |
| before-serial | 1 | 5.52 | 7.16 | 8.23 | 8.56 | 0 | true |
| before-serial | 2 | 4.84 | 6.33 | 6.74 | 7.31 | 0 | true |
| before-serial | 3 | 5.18 | 6.73 | 7.44 | 7.95 | 0 | true |
| iso-t6_release-alone | 1 | 5.27 | 7.21 | 12.06 | 18.20 | 0 | true |
| iso-t6_release-alone | 2 | 5.33 | 6.93 | 7.94 | 8.52 | 0 | true |
| iso-t6_release-alone | 3 | 5.39 | 6.88 | 8.24 | 25.83 | 0 | true |
| iso-3benches | 1 | 10.25 | 16.54 | 19.38 | 21.44 | 0 | true |
| iso-3benches | 2 | 10.93 | 19.15 | 22.59 | 34.64 | 0 | true |
| iso-3benches | 3 | 11.40 | 19.36 | 25.40 | 26.43 | 0 | true |
| iso-t6_release-lockorder | 1 | 5.27 | 8.44 | 11.74 | 14.07 | 0 | true |
| iso-t6_release-lockorder | 2 | 5.68 | 8.32 | 10.51 | 17.87 | 0 | true |
| iso-t6_release-lockorder | 3 | 9.99 | 25.19 | 33.74 | 47.84 | 0 | true |
| **after-ci** | 1 | 4.80 | 5.64 | 5.96 | 6.32 | 0 | true |
| **after-ci** | 2 | 5.55 | 6.97 | 7.73 | 8.50 | 0 | true |
| **after-ci** | 3 | 4.95 | 5.68 | 8.35 | 14.62 | 0 | true |
| after-serial | 1 | 5.00 | 5.60 | 5.85 | 5.93 | 0 | true |
| after-serial | 2 | 4.85 | 5.34 | 5.52 | 5.82 | 0 | true |
| after-serial | 3 | 4.85 | 5.48 | 6.20 | 8.49 | 0 | true |

#### gate_close_20 (cap 100 ms)

| Condition | Run | p50_ms | p95_ms | p99_ms | max_ms | failures | pass |
|---|---|---|---|---|---|---|---|
| before-ci | 1 | 9.38 | 14.72 | 23.81 | 398.15 | 0 | true |
| before-ci | 2 | 12.12 | 32.84 | 37.83 | 42.35 | 0 | true |
| before-ci | 3 | 10.61 | 16.34 | 18.86 | 92.85 | 0 | true |
| diag-ci | 1 | 10.07 | 33.59 | **114.33** | 162.76 | 0 | **false** |
| diag-ci | 2 | 10.39 | 18.48 | 48.54 | 81.06 | 0 | true |
| diag-ci | 3 | 11.13 | 18.90 | 22.06 | 25.65 | 0 | true |
| before-serial | 1 | 7.95 | 11.29 | 12.67 | 31.67 | 0 | true |
| before-serial | 2 | 8.59 | 11.23 | 11.93 | 13.45 | 0 | true |
| before-serial | 3 | 8.35 | 10.83 | 12.97 | 16.27 | 0 | true |
| iso-gate_close_20-alone | 1 | 7.97 | 9.97 | 15.45 | 26.64 | 0 | true |
| iso-gate_close_20-alone | 2 | 8.31 | 10.92 | 13.30 | 17.31 | 0 | true |
| iso-gate_close_20-alone | 3 | 8.06 | 10.87 | 14.26 | 22.38 | 0 | true |
| iso-3benches | 1 | 9.03 | 13.93 | 20.14 | 50.34 | 0 | true |
| iso-3benches | 2 | 10.51 | 15.29 | 17.97 | 51.92 | 0 | true |
| iso-3benches | 3 | 10.59 | 15.48 | 17.73 | 21.35 | 0 | true |
| iso-gate_close_20-lockorder | 1 | 8.75 | 11.68 | 14.56 | 14.96 | 0 | true |
| iso-gate_close_20-lockorder | 2 | 8.95 | 11.90 | 13.68 | 17.13 | 0 | true |
| iso-gate_close_20-lockorder | 3 | 10.60 | 14.19 | 17.22 | 46.29 | 0 | true |
| **after-ci** | 1 | 8.14 | 11.18 | 12.18 | 35.63 | 0 | true |
| **after-ci** | 2 | 8.37 | 10.07 | 11.97 | 12.20 | 0 | true |
| **after-ci** | 3 | 7.43 | 9.83 | 10.51 | 10.90 | 0 | true |
| after-serial | 1 | 6.42 | 8.18 | 9.42 | 73.30 | 0 | true |
| after-serial | 2 | 6.91 | 9.39 | 11.01 | 11.94 | 0 | true |
| after-serial | 3 | 6.52 | 8.60 | 9.89 | 10.66 | 0 | true |

Before, under the CI invocation on 4 CPUs, p99 is 2.5-8x the serial p99, the max reaches 225-398 ms,
and 1 of the 6 default-thread runs (`diag-ci-1`) fails all three caps, as the hosted runs did
(53084541040: `t6_release` p99 150.26, `t5_t6` p99 110.50; 53148361788: `t5_t6` p99 120.95,
`gate_close_20` p99 239.03). The hosted runner is slower than these 4 pinned cores, so the same
inflation there crosses the caps more often. After, the default-thread p99s (5.96-12.18 ms) match
the serial ones (5.52-11.01 ms) and the alone ones. Each after log's `CR194-RESULT` lines all have
`"failures":0,"pass":true` and each run ends `test result: ok. 6 passed`.

## Where the slow samples fall (diag-ci)

`diag-ci-*.log` show the overlap directly. In every run the first `CR223-PHASE` lines are 4
`create-start` stamps within 2 ms of each other (`gate_close_20`, `lo_forward_contention`, `t5_t6`,
`t6_release`: libtest's 4 threads). The three benches' timed loops then run together, while
`lo_forward_contention` runs its 8-worker rounds and is dropped, and `lo_forward_locks` and
`lo_inverted` are created, migrated and dropped, all inside the benches' timed loops (for example
`diag-ci-1`: `t5_t6` timed-loop-start 02:31:06.067, `lo_forward_contention` drop 02:31:08.467-09.701,
`lo_forward_locks` create to drop 02:31:09.711-11.775, `lo_inverted` create 02:31:11.787-13.492,
`t5_t6` drop-start 02:31:15.551).

Sample indices below are `i` of the loop (0-19 are the untimed warm-up, 20-219 timed).

`analyze-diag-ci.txt` (3 runs, 1800 timed samples) puts each sample, at its stop stamp, in the
window of another test it fell in (first match: that test's DROP, its CREATE + migrations, a
lock-order test body, only other bench bodies):

| bench | class | n | p50_ms | p99_ms | max_ms | over cap |
|---|---|---|---|---|---|---|
| t5_t6 | another test's DROP … WITH (FORCE) | 140 | 13.28 | 78.05 | 194.11 | 3 |
| t5_t6 | another test's CREATE + migrations | 209 | 15.41 | 54.09 | 62.43 | 4 |
| t5_t6 | a lock-order test body (+ benches) | 250 | 11.80 | 50.78 | 83.65 | 3 |
| t6_release | another test's DROP | 145 | 13.90 | 97.76 | 192.95 | 2 |
| t6_release | another test's CREATE + migrations | 299 | 14.24 | 53.12 | 66.93 | 1 |
| t6_release | a lock-order test body (+ benches) | 154 | 14.74 | 46.78 | 59.25 | 1 |
| gate_close_20 | another test's DROP | 67 | 13.40 | 81.85 | 81.85 | 0 |
| gate_close_20 | another test's CREATE + migrations | 111 | 17.20 | 114.33 | 162.76 | 2 |
| gate_close_20 | a lock-order test body (+ benches) | 422 | 9.67 | 25.56 | 115.20 | 1 |

No timed sample of the default-thread runs ran with no other test in the binary active (the
`alone` class is empty), and the other benches' timed loops cover almost all of them. Every one of
the 17 over-cap samples falls in another test's window.

## Root cause per bench

### t5_t6

Overlap with the other tests of the binary. Supporting numbers:
- Alone (`iso-t5_t6-alone`) p99 6.69 / 7.46 / 8.73 ms, serial (`before-serial`) 7.65 / 8.31 /
  8.70 ms, against 25.17-25.40 ms under the CI invocation (`before-ci`) and 66.21 ms in the failing
  `diag-ci-1`. The outbox path alone uses under a fifth of the 50 ms cap, so it is not a slowdown
  in `Queue::enqueue` / `next_batch` (the CR-194 baseline was p99 42 ms on a slower host; here
  alone it is <= 8.73).
- The other two benches are the largest single contributor: `iso-3benches` doubles p50 (4.85-5.03
  -> 10.84-13.29 ms) and triples p99 (22.98 / 24.22 / 30.12 ms, max 57.55). The lock-order tests
  alone add little (`iso-t5_t6-lockorder` p99 8.93-10.93 ms). Both together (full target) give the
  failing tail: in `diag-ci` its 10 over-cap samples fall 3 in another test's DROP window (p99 of
  those 140 samples 78.05 ms, max 194.11), 4 in another test's CREATE + migrations (p99 54.09), and
  3 in a lock-order test body (p99 50.78).
- Not warm-up: the 20 warm-up samples are untimed, and the over-cap samples of `diag-ci` are at
  sample indices 30-118 (`grep CR223-SAMPLE … t5_t6`), not at the start; alone runs have no tail.
- After the fix: `after-ci` p99 7.96 / 8.08 / 6.68 ms, equal to `after-serial` 5.56-6.40 ms.

### t6_release

Overlap with the other tests of the binary. Supporting numbers:
- Alone p99 7.94 / 8.24 / 12.06 ms, serial 6.74-8.23 ms, against 21.63-23.98 ms under `before-ci`
  and 59.25 ms in the failing `diag-ci-1` (max 192.95 ms in `diag-ci-2`). Not a slowdown in
  `Handoff::handoff`.
- The other benches triple p99 (`iso-3benches` 19.38 / 22.59 / 25.40 ms, p50 5.3 -> 10.3-11.4).
  With the lock-order tests only, p99 is 10.51-11.74 ms in 2 runs and 33.74 ms in the third
  (`iso-t6_release-lockorder-3`, p50 9.99): `lock_order_forward_contention`'s 8 workers share the
  same 4 CPUs and the same server. In `diag-ci` its 4 over-cap samples fall 2 in another test's
  DROP window (p99 97.76 ms), 1 in a CREATE + migrations window and 1 in a lock-order body.
- Not warm-up: over-cap indices 29-104, and alone runs have no tail.
- After the fix: `after-ci` p99 5.96 / 7.73 / 8.35 ms, equal to `after-serial` 5.52-6.20 ms.

### gate_close_20

Overlap with the other tests of the binary, mostly another test's CREATE + migrations. Supporting
numbers:
- Alone p99 13.30-15.45 ms, serial 11.93-12.97 ms, against 18.86-37.83 ms under `before-ci` (max
  398.15 ms in `before-ci-1`) and 114.33 ms in the failing `diag-ci-1`. The close txn itself,
  waiting for the 20 FOR SHARE holders, uses about 15 % of the 100 ms cap alone. Not a slowdown
  in the close or handoff path.
- Its 3 over-cap samples in `diag-ci` are 114.33 and 162.76 ms at indices 26 and 27 of
  `diag-ci-1` (stop stamps 02:31:09.856 and 02:31:10.075), both inside `lo_forward_locks`' CREATE +
  migrations window (02:31:09.711-11.462), right after `lo_forward_contention`'s DROP
  (02:31:08.467-09.701) (p99 of that class 114.33 ms,
  against 25.56 ms for samples in a lock-order body), and 115.20 ms at index 216. `iso-3benches`
  (the three are set up together before their loops, so no other test's CREATE + migrations falls
  inside them; only the other benches' DROPs at the end do) keeps p99 at 17.73-20.14 ms, and `iso-gate_close_20-lockorder` at 13.68-17.22 ms: the
  tail that crosses 100 ms needs the full mix, the heavy migrations of another database and the
  other benches on the same 4 CPUs at once.
- Not warm-up: the two early slow samples are 6-7 samples after the untimed warm-up, and they line
  up with another test's setup window, not with the loop start; alone runs have no such samples.
- After the fix: `after-ci` p99 12.18 / 11.97 / 10.51 ms, equal to `after-serial` 9.42-11.01 ms.

## The fix and what stays the same

`crates/toolaah-outbox/tests/m21_handoff_bench/harness.rs`:
- `static SERIAL: tokio::sync::Mutex<()>`, locked first in `run` and held until `run` returns, so
  the setup, body and teardown of each test run alone. Each test has its own tokio runtime;
  `tokio::sync::Mutex` is runtime-independent and does not poison, so a panicking test releases it
  (the body runs in a spawned task whose panic `run` catches, and the guard drops during any
  unwinding of `run` itself).
- `static RUNNING: AtomicBool` with a `Running` guard: `run` asserts that no other test is inside
  `run` and clears the flag on drop. Regression check (`guard-check-no-serial-1.log`): with the
  `SERIAL.lock()` line removed, 5 of the 6 tests fail at once with `<test>: another
  m21_handoff_bench test is running; every test must hold SERIAL (evidence/CR-223/README.md)`.
- No deadlock: the full target finishes under default threads in 33.68-35.00 s (`after-ci-*`,
  `test result: ok. 6 passed`), against 25-26 s in parallel before and 32.82-33.06 s serial.

Unchanged (`git diff origin/main -- crates/toolaah-outbox/tests/m21_handoff_bench/bench.rs
crates/toolaah-outbox/tests/m21_handoff_bench/lock_order.rs` is empty): caps 50 / 55 / 100,
`WARMUP = 20`, `TIMED = 200`, `IN_FLIGHT = 20`, `STEP`, `pct` (nearest rank), every `#[ignore]`
and assertion, the lock-order worker / round / run counts, and every `t0` and stop stamp. The lock
is taken in `run` before `CREATE DATABASE`, outside every timed span. No sample is dropped. No
product code, `ci.yml` or `contracts/sql` change.

## Hosted rust-pg-all on this PR (#1028)

Head `a850787c` (the harness fix and the local evidence), workflow run
[53238660781](https://github.com/dlmandalia/toolaah/actions/runs/53238660781). `rust-pg-all`
passes no `--nocapture`, so a passing bench prints only its `ok` line (the `CR194-RESULT` lines
appear only on failure). The `m21_handoff_bench` section of each attempt is saved next to this file.

| Attempt | Job | rust-pg-all | bench::t5_t6 | bench::t6_release | bench::gate_close_20 | target | Log |
|---|---|---|---|---|---|---|---|
| 1 | [164868539391](https://github.com/dlmandalia/toolaah/actions/runs/53238660781/job/164868539391) | success | ok | ok | ok | `6 passed; 0 failed`, 27.68s | `ci-rust-pg-all-53238660781-attempt1.log` |
| 2 | [164875786235](https://github.com/dlmandalia/toolaah/actions/runs/53238660781/job/164875786235) | success | ok | ok | ok | `6 passed; 0 failed`, 26.89s | `ci-rust-pg-all-53238660781-attempt2.log` |

In both attempts the six tests finish one after another (for example attempt 2:
`lock_order_forward_contention` 03:33:29.72, `gate_close_20` 03:33:33.16, `t5_t6` 03:33:34.22,
`t6_release` 03:33:35.00, `lock_order_forward_pg_locks` 03:33:35.25, `lock_order_inverted`
03:33:55.76), where before the three benches ended within 2 s of each other. The whole
`rust-pg-all` job is green in both attempts: no other crate failed in it.

Other checks on the PR that are red are outside `toolaah-outbox` and red on `origin/main`
(`0d9ef664`, run 53233699921) too: `rust (ubuntu-latest)` fails
`toolaah-core-bin --test pg_restart` (`pg_restart_core_recovers_without_restart`); `rust
(windows-latest)` fails `toolaah-alloc --test commit_lock_lint` (`static_lint::commit_lock_lint_fail_*`)
on this PR and `toolaah-ai-adapter --test mock_switch` on main; `ui-fidelity` was cancelled at its
30-minute limit. This PR changes no code they build or run.
