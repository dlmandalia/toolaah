# CR-184 (D-664): U3.02c live run with seeded silver stock, core on the real clock

## Run
- Commit: `f185238b` on `factory/424-cr-184-d-664` (base `origin/main` `e421f535` at run time).
- Host: WSL2 Ubuntu 24.04 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2`), Docker 29.1.3. Started 2026-12-18T01:03:16Z. 1-min load 1.27 and 28 GB available RAM just before the start (CLAUDE.md ramp limits: load not over 14, at least 8 GB free).
- Command: `bash evidence/CR-184/run.sh 2>&1 | tee evidence/CR-184/run.log`. The script is a copy of `evidence/CR-183/run.sh`, with the same driver, command, `U302C_*` env, lock, log capture and trap. It:
  - takes `flock /home/dipen/.toolaah-factory/live-u322.lock`;
  - runs `bash tests/stack-secrets.sh` and `bash deploy/images/test/build.sh` (build exit 0);
  - edits `compose.test.yml` for the run only: `name: toolaah-cr184`, the two lines that publish `127.0.0.1:55432` removed, and `environment: - TOOLAAH_TEST_REAL_CLOCK=1` on `toolaah-core`. `ss -ltn | grep -c ':55432 '` printed `0`;
  - runs `docker compose -p toolaah-cr184 -f compose.test.yml --profile full up -d --wait` (exit 0);
  - exports `TOOLAAH_REPLAY_DB_ADDR` = the scratch `toolaah-postgres` container address (`172.26.0.4:5432`), inserts one `legal_entity` row by SQL (id 1), seeds the stock (below), and runs `cargo test -p toolaah-e2e latency_ui::ui::live -- --ignored --test-threads=1 --nocapture` with the `U302C_*` variables.
- **Stock seed.** One `psql -c` transaction as `postgres` on the scratch DB (`docker compose -p toolaah-cr184 ... exec -T toolaah-postgres psql`). It inserts the supplier party `U302C-SUPPLIER` under legal entity 1 with `party_role` `supplier`, the silver buy seed trade `U302C-SEED` (`source 'ui'`), one receipt on it, and 220 bars from `generate_series(1, 220)`: commodity 1, `weight` 300000, lot `U302C-LOT` seq 1..220, `bar_no` `U302C-001`..`U302C-220`, brand `U302C`, `supplier_party_id` = the party. No `allocation` row is inserted. `run.log` shows `BEGIN`, `INSERT 0 220`, `COMMIT` and `seed exit: 0`. The seed check then printed `free silver bars (30 kg, no live allocation): 220` and `allocation rows: 0`.
- **Real clock on.** `toolaah-core.log` holds the boot line once: `toolaah-core-bin: WARN clock: TOOLAAH_TEST_REAL_CLOCK=1, the test stack runs on the real SystemClock; POST /v1/test/clock has no effect on it` (`boot line count: 1` in `run.log`).
- **Re-allot trigger.** Same as CR-181 and CR-183: no product code enqueues a `reallot` outbox row after a save (CR-181 defect a). So for each re-allot sample the driver saves a throwaway one-peti trade, inserts that save's `reallot` outbox row itself, and reads the one new `metric_latency` `path = 'reallot'` row. Neither the script nor the driver calls the test clock endpoint.
- **Logs and teardown.** The core, bridge, ai-adapter and stub logs were captured before `docker compose -p toolaah-cr184 ... down -v` (`down exit: 0`). Then the trap ran `git checkout -- compose.test.yml`. After that, `git status --porcelain -- compose.test.yml` printed nothing, `docker compose -p toolaah-cr184 ps -a` listed no container, and `docker volume ls --filter label=com.docker.compose.project=toolaah-cr184 -q` printed nothing. No command named the shared `toolaah-test` project.

## Results
**U3.02c did not pass. Re-allot now gives 200 valid samples, all `ok`, but its p95 (1000238 us) is over the 700000 us limit. The pickup hop accounts for almost all of it.**

| flow | attempts | valid n | incomplete | p50 | p95 | p99 | max |
|---|---|---|---|---|---|---|---|
| Save | 200 | 200 | 0 | 4539 us | 5599 us | 6060 us | 8710 us |
| Dashboard | 200 | 200 | 0 | 1432 us | 1928 us | 2321 us | 4128 us |
| Re-allot | 200 | 200 | 0 | 987547 us | 1000238 us | 1003775 us | 1010636 us |

Re-allot hop p95 (`summary.json`): pickup 993227 us, snapshot 2574 us, solve 129 us, alloc txn 4121 us, fanout 2541 us; sum 1002592 us.

- **The seed fixed CR-183 defect a.** Every re-allot was feasible. The after-run section of `run.log` shows `metric_latency` `reallot | ok | 200` (no `error` rows), `reallot` outbox `DONE | 200`, allocations `COMMITTED | 200`, and 20 free silver bars left (220 - 200). That is one bar committed per `ok` re-allot. `toolaah-core.log` has no `infeasible` line. As expected, it has 92 `toolaah-alloc: allotment_bar_cap_hit=1` lines (free bars 220 down to 129, above the 128 cap). The cap is harmless here, because one bar fills a one-peti trade.
- **Retries are gone too (CR-183 defect b).** No re-allot failed, so nothing was retried. Every sample saw exactly its own row (incomplete 0).
- **Why the gate fails.** `summary.json` has `"pass": false`, reason `P95Over { flow: Reallot, p95_us: 1000238, limit_us: 700000 }`. The product's share of a re-allot (snapshot + solve + alloc txn + fanout) is about 9.4 ms at p95. The pickup is about 1 s at p50 and p95. That is the worker's 1 s recheck (`holding::RECHECK`): an outbox row the driver inserts from outside fires no in-process `Notify`, so the worker only sees it on the next recheck. Only a save that enqueues its own re-allot (CR-181 defect a) would give a real pickup time. That change is out of scope here. See `defects.md` row a.
- Save and dashboard are client-side request-to-response times, as in CR-173, CR-181 and CR-183. Both are well inside their gates.
- `evidence/U3.02c/` was not written: `pass` is false.

## Correction to the issue's cause 1
The issue (and CR-183 `defects.md` row a) said the throwaway trade asked for 300000 kg, 10000 petis over the 128-bar solver cap. That is a units misread. Wire `qty.value` is a string i64 at 1e-4 of the base unit (`contracts/openapi/core-v1.yaml`, `Qty.value`). So `"300000"` kg is 30 kg, exactly one silver peti (`package_qty` 300000 in `contracts/sql/0001_unit_commodity.sql`). The issue's `"30"` would be 0.003 kg. The driver keeps `"300000"`, now named `SILVER_PETI_QTY_E4` and pinned by `real_clock_reallot_trade_is_one_silver_peti`. The only change the re-allot needed was stock on the stack, and this run confirms it: 200 of 200 re-allots `ok` with the same qty.

## Files
- `run.sh`: the run script. `run.log`: its full output.
- `summary.json`: the live test's `summary_json()`.
- `toolaah-core.log`, `toolaah-wa-bridge.log`, `toolaah-ai-adapter.log`, `toolaah-gowa-stub.log`: the service logs, taken before `down -v`. The ai-adapter logged nothing.
- `red.log`: the pin test failing with `SILVER_PETI_QTY_E4` temporarily set to `"30"` (diff included).
- `linux.log`, `windows.log`: `cargo test --locked -p toolaah-e2e latency_ui::ui::real_clock` (27 `real_clock_*` tests, all passing) on Linux and from the Windows host.
- `defects.md`: what the run showed the stack cannot do yet.
