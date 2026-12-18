# CR-183 (D-663): U3.02c live run with the test-stack core on the real clock

## Run
- Commit: `0246aeba` on `factory/423-cr-183-d-663` (base `origin/main` `a2e6096f` at run time).
- Host: WSL2 Ubuntu 24.04 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2`), Docker 29.1.3. Started 2026-12-18T00:04:13Z.
- Command: `bash evidence/CR-183/run.sh 2>&1 | tee evidence/CR-183/run.log`. The script is a copy of `evidence/CR-181/run.sh`, with the same driver, command, `U302C_*` env, lock, log capture and trap. It:
  - takes `flock /home/dipen/.toolaah-factory/live-u322.lock`;
  - runs `bash tests/stack-secrets.sh` and `bash deploy/images/test/build.sh` (build exit 0);
  - edits `compose.test.yml` for the run only: `name: toolaah-cr183`, the two lines that publish `127.0.0.1:55432` removed, and `environment: - TOOLAAH_TEST_REAL_CLOCK=1` on `toolaah-core`. The run log shows that diff and the composed core environment (`TOOLAAH_TEST_REAL_CLOCK: "1"`). `ss -ltn | grep -c ':55432 '` printed `0`;
  - runs `docker compose -p toolaah-cr183 -f compose.test.yml --profile full up -d --wait` (exit 0);
  - exports `TOOLAAH_REPLAY_DB_ADDR` = the scratch `toolaah-postgres` container address (`172.26.0.4:5432`), inserts one `legal_entity` row by SQL for `U302C_LEGAL_ENTITY_ID`, and runs `cargo test -p toolaah-e2e latency_ui::ui::live -- --ignored --test-threads=1 --nocapture` with the `U302C_*` variables.
- **Real clock on.** `toolaah-core.log` holds the boot line once: `toolaah-core-bin: WARN clock: TOOLAAH_TEST_REAL_CLOCK=1, the test stack runs on the real SystemClock; POST /v1/test/clock has no effect on it` (`boot line count: 1` in `run.log`).
- **Re-allot trigger.** As in CR-181: no product code enqueues a `reallot` outbox row after a save (CR-181 defect a). So per re-allot sample the driver saves a throwaway trade, inserts that save's `reallot` outbox row itself and reads the one new `metric_latency` `path = 'reallot'` row. A driver-inserted row fires no in-process `Notify`, so its pickup includes up to one worker recheck (`holding::RECHECK`, 1 s). Neither the script nor the driver calls the test clock endpoint.
- **Logs and teardown.** The core, bridge, ai-adapter and stub logs were captured before `docker compose -p toolaah-cr183 ... down -v` (`down exit: 0`). `git checkout -- compose.test.yml` then ran from the trap, `git status --porcelain -- compose.test.yml` printed nothing, and `docker compose -p toolaah-cr183 ps -a` listed no container.

## Results
**U3.02c did not pass. Re-allot valid n = 0: every re-allot the worker ran failed as infeasible.**

| flow | attempts | valid n | incomplete | p50 | p95 | p99 | max |
|---|---|---|---|---|---|---|---|
| Save | 200 | 200 | 0 | 5197 us | 5787 us | 6156 us | 7197 us |
| Dashboard | 200 | 200 | 0 | 1461 us | 1655 us | 1881 us | 2920 us |
| Re-allot | 200 | 0 | 200 | - | - | - | - |

- **The real clock fixed the pickup (CR-181 defect b).** On the `FakeClock` (CR-181) the worker never woke, no `reallot` row was written and the flow stopped after one sample as `Unsupported`. Here the worker picked up the driver's rows on real time, and core wrote 650 `metric_latency` `path = 'reallot'` rows during the run (`after the run` query in `run.log`).
- **But every one of them has `outcome = error`.** `toolaah-core.log` has 671 lines `toolaah-core-bin: reallot: trade <id>: VALIDATION (1001): re-allot infeasible: no plan satisfies the pins and quantities`, for all 200 driver trades (ids 201 to 400). M12 `AllocService::reallot` cannot place the throwaway trade's 300000 kg: the stack has nothing to allocate it from. On `Err` the worker hands the row back with `Queue::fail`, so each row stays `NEW` (`NEW | 200` after the run) and is retried after the M21 backoff, writing another `error` row each time.
- **Why every sample is incomplete.** 48 samples saw their own single row with `outcome error (want ok)`. The other 152 saw 2 to 8 new rows in their wait window (85 x 2, 40 x 3, 21 x 4, 5 x 5, 1 x 8): retries of earlier samples' rows land there too, and with no trade key on `metric_latency` (CR-181 defect c) the driver cannot tell which row is its own.
- **Summary.** `summary.json` is the run's `summary_json()` output: `"pass": false`, `"reallot_n": 0`, reason `TooFewSamples { flow: Reallot, n: 0 }`. Save and dashboard are client-side request-to-response times, as in CR-173 and CR-181, and are well inside their gates.
- `evidence/U3.02c/` was not written. What blocks it now is outside this job's owned paths (`defects.md` row a): the stack needs stock the driver's re-allot can be solved against, or a driver trade that fits what the stack seeds.

## Files
- `run.sh`: the run script. `run.log`: its full output.
- `summary.json`: the live test's `summary_json()`.
- `toolaah-core.log`, `toolaah-wa-bridge.log`, `toolaah-ai-adapter.log`, `toolaah-gowa-stub.log`: the service logs, taken before `down -v`. The ai-adapter logged nothing.
- `red.log`, `linux.log`, `windows.log`: the unit tests (`crates/toolaah-core-bin/tests/real_clock.rs`) red before the implementation, then green on Linux and from the Windows host.
- `defects.md`: what the run showed the stack cannot do yet.
