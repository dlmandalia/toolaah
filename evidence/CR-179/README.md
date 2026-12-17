# CR-179 (D-659): core writes `metric_latency` rows (µs): WA t0..t7, UI save, re-allot G7 points

## Run
- Commit: `7ec9592f` on `factory/419-cr-179-d-659` (base `origin/main` `b4adafd2` at run time).
- Host: WSL2 Ubuntu 24.04 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2`), Docker 29.1.3. Started 2026-12-17T19:05:04Z.
- Command: `bash evidence/CR-179/run.sh "$PWD" > /tmp/cr179-run.log 2>&1`, copied here as `run.log`. The script is modelled on `evidence/CR-176/run.sh` and `evidence/CR-177/run.sh`. It:
  - takes `flock /home/dipen/.toolaah-factory/live-u322.lock`;
  - runs `bash tests/stack-secrets.sh` and `bash deploy/images/test/build.sh` (build exit 0);
  - edits `compose.test.yml` for the run only: `name: toolaah-cr179`, and the two lines that publish `127.0.0.1:55432` removed. `ss -ltn | grep -c ':55432 '` printed `0`;
  - runs `docker compose -p toolaah-cr179 -f compose.test.yml --profile full up -d --wait` (exit 0);
  - adds `ai.chain.wa_intent` = `[{"provider":"mock","cap_ms":null}]` as a new Settings version and restarts core, as CR-176 did, so the cloud cases reach the mock AI.
- **Logs and teardown.** The core, bridge, ai-adapter and stub logs were captured before `docker compose -p toolaah-cr179 ... down -v` (`down exit: 0`). `git checkout -- compose.test.yml` then ran from the trap, `git status --porcelain -- compose.test.yml` printed nothing, and `docker compose -p toolaah-cr179 ps -a` listed no container.

## Results
**U3.01 replay.** `cargo test -p toolaah-e2e replay -- --include-ignored --test-threads=1`: `replay_records_t0_to_t7_per_message ... ok`. `metric_latency` held 0 rows before the replay and 174 WA rows after it, plus 7 `ui_save` rows from the harness's own trade saves:

| path | outcome | rows |
|---|---|---|
| `code` | `ok` | 145 |
| `cloud` | `ok` | 29 |
| `ui_save` | `ok` | 7 |

All 174 WA rows have t0..t7 non-null, and all 174 satisfy t0 <= t1, t6 <= t7 and t2 <= t3 <= t4 <= t5 <= t6. t0, t1 and t7 are the bridge's Unix µs (the stack's fake wall clock, e.g. `1795496400000000`); t2..t6 are core's monotonic µs on the test stack's `FakeClock`, so points inside one fake-clock step are equal. Core logged no `metrics: ... row not written` line.

The suite exits 101 because of four other tests, the same four that failed in `evidence/CR-176/run.log` before this change: `at_nfr_1_a` (reply p95 9515 ms > 8000 ms), `at_nfr_4_a`, `golden_wa_set_wired_replay_harness_p_smoke` and `replay_duplicate_webhook_is_idempotent` (GC-01a / GC-01i / GC-03a writes). They are WA business outcomes and latency; this job changes neither.

**UI save and re-allot.** `POST /v1/parties` 201, `POST /v1/trades` 201 (trade 99, version 1), `PATCH /v1/trades/99` with `If-Match 1` 200 (version 2, `reallot_state` `PENDING`). No product code enqueues a `reallot` row after a save (defects row b), so the script inserted `INSERT INTO outbox (kind, payload) VALUES ('reallot', '{"trade_id":99,"version":2}')` by psql. After one `POST /v1/test/clock {"advance_ms":1000}` the row was `DONE`. `metric_latency` then had:

| path | t_commit | t_pickup | t_solve0 | t_solve1 | t_alloc_commit | t_visible | outcome |
|---|---|---|---|---|---|---|---|
| `reallot` | 523500000 | 524500000 | 524500000 | 524500000 | 524500000 | 524500000 | `ok` |
| `ui_save` (9 rows: 7 from the replay, the create and the PATCH) | t5 | | | | | | `ok` |

The `reallot` row's t_commit is the PATCH's `ui_save` t_commit (523500000), and its six points are all non-null and non-decreasing (`reallot rows ok with all six points non-null and non-decreasing: 1`). The 1 s step between t_commit and t_pickup is the fake-clock advance; the solve and M12 commit fall inside one fake-clock instant.

The diagnostic `select id, version, reallot_state from trade` failed (`column "reallot_state" does not exist`): the PATCH response already showed the state, and the check is not used by the result.

**U3.02c driver.** `tests/e2e/latency/ui/real_clock.rs:163` still answers `ReallotError::Unsupported(Unsupported::reallot())`, so U3.02c cannot read these rows yet (defects row g).

## Unit tests, Linux and Windows
`linux-CR-179.log` and `windows-CR-179.log` run the same commands, both exit 0:
`cargo test --locked -p toolaah-metrics -p toolaah-alloc --lib` (stamp book eviction and µs conversions; M12 stamp scope) and `cargo test --locked -p toolaah-core-bin --test wire_wa --test wire_trades --test workers -- cr179` (the WA, UI save and re-allot decorators, including the `Metrics` `Err` and never-resolving cases). The Windows host's Rust toolchains cannot link (msvc: `link.exe` not found; gnu: `dlltool.exe` not found), so `windows-CR-179.log` runs the commands in WSL2 launched from Windows PowerShell (`powershell.exe -> wsl.exe`), as `evidence/U2.53/windows-test.log` did (WSL2 counts as the Windows host).

## Files
- `run.sh`: the run script.
- `run.log`: the full run output.
- `toolaah-core.log`, `toolaah-wa-bridge.log`, `toolaah-ai-adapter.log` (empty: the ai-adapter logs nothing, as in CR-176 and CR-177), `toolaah-gowa-stub.log`: container logs captured before `down -v`.
- `linux-CR-179.log`, `windows-CR-179.log`: the unit-test runs.
- `defects.md`: what is still open, and who owns it.
