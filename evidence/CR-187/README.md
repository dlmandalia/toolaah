# CR-187 (D-667): the NFR-1 reply latency counts each millisecond once; two live U3.01 runs

## Change
- **Fake-clock step, option (c).** `tests/e2e/replay/runner.rs` `Runner::replay_message` advances core and bridge on each unsettled poll by `timing::fake_step_ms(phase, real_since_last, step_ms)`, a pure helper in `tests/e2e/replay/timing.rs`, instead of a fixed `step_ms`.
  - While the message's claim is `IN_PROGRESS` and t7 has not been seen (`PollPhase::InProgress`), the step is the whole real ms since the previous advance. Real time is read through `Stopwatch`, and the sub-ms remainder is carried.
  - With no claim row yet (`NoClaim`), or once t7 is seen (`Replied`), the step is `step_ms` (250), as before.
  - A zero step sends no `advance_ms` call. `fake_advance_ms` is still exactly what was added to `advanced` before the poll that first saw t7.
- **Count once.** `TimingRecord::reply_latency_ms` returns `max(wall, fake_advance_ms)` instead of `wall + fake_advance_ms`. It still returns `None` without both t0 and t7. The doc comments and both module docs cite CR-187 / D-667.
- **No threshold moved.** `DEADLINE_*`, `MAX_REPLY_MS`, `OVERHEAD_*`, `FULL_SET_BUDGET` and every `Config` default are unchanged. No assertion was removed or loosened. Only the unit pin `Some(3_333)` became `Some(2_000)`, with a CR-187 comment, plus a wall-greater-than-fake case `Some(1_333)`.
- **Prints.** `at_nfr_1_a` prints `NFR-1 reply p95 <p95> ms, max <max> ms, n <n>` and one line per path class before its assertions. `full_golden_set_replays_within_5_min_on_fake_clock` prints its wall time (`println!` only, added so Requirement 10 can report it).

### Why option (c)
- **(a)** (advance only while core waits on a fake-clock timer) needs the harness to know when core is sleeping on its `Clock`. Core does not expose that, and getting it needs a change in `crates/**` (a timer-state endpoint or hook), which is read-only for this job.
- **(b)** (`max(wall, fake)` alone) leaves the inflated fake term in place. The runner moves 250 ms of fake time per poll of about 20 to 40 ms real, so a 1 s real provider wait already shows about 6 to 12 s of fake advance. `max` would pick that inflated term, and the p95 would stay near the old 9.3 to 9.7 s.
- **(c)** makes the fake clock follow real time while core works on the claim, so wall and fake measure the same interval, and `max` counts it once. A wait that only fake time ends still counts: a core timer before t7 now takes that much real time (it counts once, as on a real clock), and any fixed-step jump in the `NoClaim` phase shows through `max`. The fake term is never dropped (unit test `harness_cr187_fake_only_timer_2000ms_still_counted`).

## Unit tests (no stack)
`cargo test -p toolaah-e2e replay::tests::harness_ -- --test-threads=1`: 24 passed, including the 7 `harness_cr187_*` tests and the updated `harness_timing_record_and_percentiles`.
- `harness_cr187_mock_provider_800ms_real_wait_counted_once`: a `std::thread` mock provider sleeps 800 ms, then sets a flag. The test polls in the `IN_PROGRESS` phase with `Config::default()`'s `poll_pause` and `step_ms`, and t0/t7 come from `Stopwatch::wall_micros()`. It asserts the latency is at least 800 and below 1600, and that `fake_advance_ms` is at most wall + one `step_ms`.
- `harness_cr187_fake_only_timer_2000ms_still_counted`: a mock core timer fires once the fake advance reaches 2000 (`NoClaim` phase, 8 fixed steps). It asserts the latency is at least 2000 and the wall is under 2000.
- `harness_cr187_fake_step_rule_per_phase`, `harness_cr187_reply_latency_max_edges`, `harness_cr187_source_counts_once`, `harness_cr187_thresholds_and_config_unchanged` and `harness_cr187_at_nfr_1_a_prints_p95` pin the helper rule, the `max` edges (`None` without t0 or t7, t7 before t0), the source rules (no sum, no fixed-step `advance_ms`, CR-187 in the module docs, no `Instant::now`), the unchanged constants and the p95 print.
- **Red first** (`red.log`): with a stub helper (fixed step) and the old sum, 6 tests failed. The 800 ms provider was reported as `10551 ms (wall 801, fake 9750): counted twice`, which is D-667 reproduced.
- **Cross-OS:** `linux-CR-187.log` (Linux) and `windows-CR-187.log` (WSL2 launched from Windows PowerShell, `powershell.exe -> wsl.exe`, as CR-179 did, because the Windows host's Rust toolchains cannot link). Both exit 0, 24 passed.

## Runs
Both counted runs:
- Host: WSL2 Ubuntu 24.04.4 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2 x86_64`), Docker 29.1.3.
- Commit: `45c5718f` on `factory/427-cr-187-d-667`. That is the harness fix `cbb17f23`, `run.sh` `84095e01` and the full-set wall print `45c5718f`. `origin/main` was `0cd20342` at run time; the branch base is `a923e0a6`.
- Each run started a fresh `toolaah-cr187` scratch stack under `flock /home/dipen/.toolaah-factory/live-u322.lock`, with `bash tests/stack-secrets.sh`, `bash deploy/images/test/build.sh` (build exit 0) and the temporary `compose.test.yml` edit (`name: toolaah-cr187`, 55432 not published: `ss -ltn | grep -c ':55432 '` printed `0`). It then ran `up -d --wait` (exit 0) and added `ai.chain.wa_intent` = mock, then restarted core (exit 0).
- Each run ended with: the four container logs captured, `down -v` on `toolaah-cr187` (`down exit: 0`), `git checkout -- compose.test.yml`, an empty `git status --porcelain -- compose.test.yml`, and no container in `docker compose -p toolaah-cr187 ps -a`.

| | run 1 | run 2 |
|---|---|---|
| started | 2026-12-21T00:10:26Z | 2026-12-20T23:53:19Z |
| command | `CR187_OUT=evidence/CR-187/run-1 bash evidence/CR-187/run.sh "$PWD" > evidence/CR-187/run-1/run.log 2>&1` | `CR187_OUT=evidence/CR-187/run-2 bash evidence/CR-187/run.sh "$PWD" > evidence/CR-187/run-2/run.log 2>&1` |
| QUORUM_LOST (core log) | 0 | 0 |
| 503 / 504, core log | 0 / 0 | 0 / 0 |
| 503 / 504, bridge log | 0 / 0 | 0 / 0 |
| core health after the replay | 200 | 200 |
| replay suite | 34 passed, 2 failed (exit 101) | 35 passed, 1 failed (exit 101) |

Run 2 was executed before run 1. The first run-1 attempt at `45c5718f` was invalid (504s, see below), so it was moved to `invalid-2/` and run 1 was re-run after run 2.

### `at_nfr_1_a` (NFR-1), both runs `ok`
| | run 1 p95 / max / n | run 2 p95 / max / n | deadline (p95) |
|---|---|---|---|
| all | 1072 / 1141 / 24 ms | 1170 / 1173 / 24 ms | 8000 ms (cloud); max < 60000 ms |
| Code | 528 / 528 / 14 ms | 505 / 505 / 14 ms | 6000 ms |
| Cloud | 1141 / 1141 / 10 ms | 1173 / 1173 / 10 ms | 8000 ms |

Before this change, the same test failed at a p95 of 9515 ms (`evidence/CR-179/run.log`); D-667 gives 9.3 to 9.7 s. The corpus has no `File` path message with a reply, so no File line is printed.

### `full_golden_set_replays_within_5_min_on_fake_clock`
Run 1: `full golden set wall 26478 ms, 18 cases (budget 300000 ms)`. Run 2: `26972 ms`. Both are `ok`. The new step rule keeps the full set far inside the 5 min budget, and no message hit `max_real` (30 s).

### Every replay test
| test | run 1 | run 2 | superseded-1 (not counted) |
|---|---|---|---|
| `at_nfr_1_a` | ok | ok | ok |
| `at_nfr_4_a` | FAILED | FAILED | FAILED |
| `clock_advance_and_set_on_core_and_bridge` | ok | ok | ok |
| `full_golden_set_replays_within_5_min_on_fake_clock` | ok | ok | ok |
| `golden_corpus_has_every_booking_case` | ok | ok | ok |
| `golden_wa_set_wired_replay_harness_p_smoke` | ok | ok | ok |
| `replay_corpus_twice_same_result` | ok | ok | ok |
| `replay_duplicate_webhook_is_idempotent` | ok | ok | ok |
| `replay_harness_overhead_within_5_20_50_ms` | ok | ok | ok |
| `replay_missing_ai_fixture_key_fails_closed` | ok | ok | ok |
| `replay_records_t0_to_t7_per_message` | FAILED | ok | ok |
| `replay_zero_write_cases_write_nothing` | ok | ok | ok |
| `harness_alloc_target_fails_closed` | ok | ok | ok |
| `harness_corpus_loader_fails_closed` | ok | ok | ok |
| `harness_cr187_at_nfr_1_a_prints_p95` | ok | ok | ok |
| `harness_cr187_fake_only_timer_2000ms_still_counted` | ok | ok | ok |
| `harness_cr187_fake_step_rule_per_phase` | ok | ok | ok |
| `harness_cr187_mock_provider_800ms_real_wait_counted_once` | ok | ok | ok |
| `harness_cr187_reply_latency_max_edges` | ok | ok | ok |
| `harness_cr187_source_counts_once` | ok | ok | ok |
| `harness_cr187_thresholds_and_config_unchanged` | ok | ok | ok |
| `harness_db_addr_from_override` | ok | ok | ok |
| `harness_given_absent_or_null_is_default` | ok | ok | ok |
| `harness_given_dates` | ok | ok | ok |
| `harness_given_fails_closed` | ok | ok | ok |
| `harness_given_kg_and_tds_units` | ok | ok | ok |
| `harness_given_loads_each_key` | ok | ok | ok |
| `harness_given_real_corpus` | ok | ok | ok |
| `harness_rewrite_and_check` | ok | ok | ok |
| `harness_seed_bullion_jid_sql` | ok | ok | ok |
| `harness_seed_isolate_sql_scope` | ok | ok | ok |
| `harness_seed_party_upsert_sql` | ok | ok | ok |
| `harness_seed_steps_order_restarts_only_when_added` | ok | ok | ok |
| `harness_seed_toml_parse` | ok | ok | ok |
| `harness_timing_record_and_percentiles` | ok | ok | ok |
| `harness_unreachable_stack_is_an_error` | ok | ok | ok |

`at_nfr_4_a` fails in every run on `GC-03a: asks: expected 1, got 0`. `replay_records_t0_to_t7_per_message` failed in run 1 on `GC-04a RPL66319C08D94D81A2D9BN24: points out of order`. Both are in `defects.md`. `replay_corpus_twice_same_result` (GC-04a writes) and the GC-02e t7 check passed in both runs.

### UI save and re-allot section (kept from CR-179)
In both runs, `POST /v1/parties` returned 201, `POST /v1/trades` 201 (trade 122, version 1), and `PATCH /v1/trades/122` with `If-Match 1` 200 (version 2, `reallot_state` `PENDING`). The fixed query `select id, version from trade where id = 122` printed the row with no `ERROR`; no run log has `column "reallot_state" does not exist`. `select id, state from outbox where kind = 'reallot' ...` showed rows 331 to 333: 331 DONE, 332 and 333 NEW in run 1; all three NEW in run 2. The row the script inserts by psql (333) did not reach DONE in 30 one-second advances, so the script printed `result: FAIL` for this section in both runs. `metric_latency` had 2 `reallot` rows with all six points non-null and non-decreasing, and 9 `ui_save` rows. This section is outside the NFR-1 measure; see `defects.md` row 3.

## Invalid and superseded runs (kept, not counted)
- `invalid-1/` (2026-12-20T22:26:01Z, `84095e01`): `up --wait` exit 1. Core went unhealthy at startup, and `toolaah-core.log` has 1 line of `QUORUM_LOST (3001): standby vps not streaming in sync with flush lag <= 50 ms`. No replay ran.
- `superseded-1/` (2026-12-20T22:56:44Z, `84095e01`): a valid run (QUORUM_LOST 0, 503/504 0, health 200). Its results: `at_nfr_1_a` ok, p95 1065 / max 1114 / n 24 (Code 524, Cloud 1114); only `at_nfr_4_a` failed (GC-03a asks). It is not counted because it ran before the full-set wall print existed, so Requirement 10's wall time cannot be read from it. Both counted runs are on `45c5718f`.
- `invalid-2/` (2026-12-20T23:18:48Z, `45c5718f`): the bridge logged 2 `inbound_failed` lines with `"status":504` (core answered two inbound webhooks with 504). QUORUM_LOST was 0 and health 200, but a 504 makes the run invalid. It is not counted. Its replay pass/fail matched run 2 (`at_nfr_1_a` ok, p95 1073 / max 1084 / n 23; only `at_nfr_4_a` failed), and its full-set wall was 93012 ms.

## Files
- `run.sh`: the run script (a copy of `evidence/CR-179/run.sh`; the header lists the changes).
- `run-1/`, `run-2/`: `run.log` and the four container logs (`toolaah-ai-adapter.log` is empty: the ai-adapter logs nothing, as in CR-176 to CR-179).
- `invalid-1/`, `invalid-2/`, `superseded-1/`: the runs that are not counted, kept with their logs.
- `red.log`: the red run of the new tests on the stub.
- `linux-CR-187.log`, `windows-CR-187.log`: the unit-test runs.
- `defects.md`: failures in the counted runs, the named flakes, and owners.
