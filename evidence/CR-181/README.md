# CR-181 (D-661): U3.02c real-clock driver reads re-allot G7 points from `metric_latency`

## Run
- Commit: `06f8cc77` on `factory/421-cr-181-d-661` (base `origin/main` `65dffa4d` at run time).
- Host: WSL2 Ubuntu 24.04 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2`), Docker 29.1.3. Started 2026-12-17T20:23:48Z.
- Command: `bash evidence/CR-181/run.sh 2>&1 | tee evidence/CR-181/run.log`. The script is modelled on `evidence/CR-173/run.sh`, with the per-service logs of `evidence/CR-179/run.sh`. It:
  - takes `flock /home/dipen/.toolaah-factory/live-u322.lock`;
  - runs `bash tests/stack-secrets.sh` and `bash deploy/images/test/build.sh` (build exit 0);
  - edits `compose.test.yml` for the run only: `name: toolaah-cr181`, and the two lines that publish `127.0.0.1:55432` removed. `ss -ltn | grep -c ':55432 '` printed `0`;
  - runs `docker compose -p toolaah-cr181 -f compose.test.yml --profile full up -d --wait` (exit 0);
  - exports `TOOLAAH_REPLAY_DB_ADDR` = the scratch `toolaah-postgres` container address (`172.26.0.4:5432`), inserts one `legal_entity` row by SQL for `U302C_LEGAL_ENTITY_ID`, and runs `cargo test -p toolaah-e2e latency_ui::ui::live -- --ignored --test-threads=1 --nocapture` with the `U302C_*` variables.
- **Re-allot trigger.** No product code enqueues a `reallot` outbox row after a save (CR-179 defect b). So per re-allot sample the driver saves a throwaway trade, then inserts that save's `reallot` outbox row itself (`{"trade_id", "version"}`, the version the PATCH returned, as bind parameters), and reads the one new `metric_latency` `path = 'reallot'` row. Neither the script nor the driver calls `/v1/test/clock`.
- **Logs and teardown.** The core, bridge, ai-adapter and stub logs were captured before `docker compose -p toolaah-cr181 ... down -v` (`down exit: 0`). `git checkout -- compose.test.yml` then ran from the trap, `git status --porcelain -- compose.test.yml` printed nothing, and `docker compose -p toolaah-cr181 ps -a` listed no container.

## Results
**U3.02c did not pass. Re-allot is `Unsupported`: no re-allot sample was collected.**

| flow | attempts | valid n | incomplete | p50 | p95 | p99 | max |
|---|---|---|---|---|---|---|---|
| Save | 200 | 200 | 0 | 4884 us | 5976 us | 6546 us | 7196 us |
| Dashboard | 200 | 200 | 0 | 1504 us | 1729 us | 1922 us | 2833 us |
| Re-allot | 1 (stopped) | 0 | - | - | - | - | - |

- **Re-allot.** On the first sample the driver's outbox row stayed `NEW`, and no `metric_latency` re-allot row came within `REALLOT_TIMEOUT` (10 s). The driver stopped the flow as `Unsupported(Reallot): the stack picked up no driver-triggered re-allot ...`, as the spec's first guard requires. Waiting 200 x 10 s would prove nothing more. The cause is the test stack's `FakeClock` (`defects.md` row b): core's worker recheck is a fake-clock sleep, and an outbox row inserted from outside wakes no worker.
- **Summary.** `summary.json` is the run's `summary_json()` output: `"pass": false`, `"reallot_n": 0`, with the one reason `TooFewSamples { flow: Reallot, n: 0 }`. Save and dashboard are client-side request-to-response times, as in CR-173. They are well inside their gates.
- `evidence/U3.02c/` was not written. U3.02c evidence needs a real-clock core, or a save that enqueues its own re-allot, or both. That is a stack or product follow-up (`defects.md` rows a and b), not this job.

## Files
- `run.sh`: the run script. `run.log`: its full output.
- `summary.json`: the live test's `summary_json()`.
- `toolaah-core.log`, `toolaah-wa-bridge.log`, `toolaah-ai-adapter.log`, `toolaah-gowa-stub.log`: the service logs, taken before `down -v`. The ai-adapter logged nothing.
- `defects.md`: what the run showed the stack cannot do yet.
