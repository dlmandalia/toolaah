# CR-192 (D-672): the replay runner credits a message only with its own sends. Live U3.01: no clean sequence of three (BLOCKED)

## Status
- **Done:** the attribution fix in `tests/e2e/replay/runner.rs` and the `harness_cr192_*` tests (red, then green). There are logs for Linux and for Windows. `run.sh` has the reallot insert dropped.
- **Not done: three consecutive clean live runs.** Only one of the three runs was valid (`failed-1/`). It failed `replay_corpus_twice_same_result` on GC-03a. The cause is the final-message wait, not this change (`defects.md` row 1). The fix would change `satisfied`'s wait logic, which this spec forbids, so no new sequence was started. A re-run without a fix would only be a retry. The other two runs are invalid (QUORUM_LOST, bridge 504s). A new CR, or an owner decision on the wait, is needed before the three-run proof can be done.

## Change
- **`attributable(s, current_id, earlier_ids, t0_micros)`** is a pure function in `runner.rs`. Its rules, in order:
  1. A send whose `target_msg_id()` is an earlier message id of the case is dropped (false).
  2. A send that targets the current message is kept (true).
  3. Any other send is kept only if `received_at_micros >= t0_micros`.
- **`first_reply(sends, current_id, earlier_ids, t0_micros)`** returns the first attributable send in arrival order that is not a 👀 reaction.
- **`Runner::replay_message`** now gets `earlier = &p.msg_ids[..i]` from `replay_prepared`. Each poll's sends are filtered by `relevant(s, p)`, then by `attributable(s, id, earlier, t0)`. t7 comes from `first_reply`. `satisfied` receives only the attributable subset. `fake_advance_ms` is still set on the poll that first sees t7, and the CR-187 step rule is unchanged.
- **Unchanged:** `out.sends`, the DB counts, `check()` and `comparable()` are still case-wide and filtered by `relevant` only. `relevant`, `check`, `Config::default`, `is_ordered`, every threshold and budget, and every golden case are unchanged. `satisfied` became `pub`, and its body is unchanged. `tests.rs` only has additions. `timing.rs`, `corpus.rs`, `stub.rs` and `tests/golden` are untouched.
- **Module doc:** the `runner.rs` module doc has a new CR-192 / D-672 paragraph. The CR-170 and CR-187 paragraphs are kept.

### Why drop, not wait
A non-final message has no `expect`, so "every send it should produce" is not defined for it. Waiting would need a new expectation per message, or a fixed extra wait, and both change the timing and the 5 min budget. Dropping is exact and costs nothing:
- A send that quotes an earlier message is never this message's.
- A send with no target that arrives before t0 cannot be this message's, because t0 is when this message's webhook was posted.

A send with no target that arrives at or after t0 is still accepted. Group asks may not quote the message, and GC-02e-style cases would lose their t7 otherwise.

## Unit tests (no stack)
`cargo test -p toolaah-e2e replay::tests::harness_ -- --test-threads=1`: 31 passed. That is the 24 existing tests, including every `harness_cr187_*` test, plus 7 `harness_cr192_*` tests:
- `harness_cr192_late_prev_send_is_not_next_t7`: the race.
  - (a) is a `PREV` reply sent 5 ms before t0.
  - (b) is a 👀 on `CUR` at +40 ms.
  - (c) is the `CUR` reply at +900 ms.
  - `first_reply` returns (c), and the record `is_ordered()`.
- `harness_cr192_late_untargeted_send_before_t0_dropped`: the same race with no target id on (a). It also covers t0 - 1 us.
- `harness_cr192_earlier_target_after_t0_dropped`: a send to an earlier id is dropped at t0, +1 ms, +900 ms and +60 s, as text and as a reaction.
- `harness_cr192_own_and_untargeted_after_t0_attributable`: own sends count, and a send with no target at or after t0 counts. Only 👀 is skipped, so a 👍 is a result.
- `harness_cr192_first_reply_arrival_order`
- `harness_cr192_prev_sends_do_not_satisfy_final_wait`: a GC-04a-style `expect` (writes 2, 👀, no `reply_re`) is not met by `PREV`'s 👀 and result. It is met by `CUR`'s own.
- `harness_cr192_runner_source_uses_rule`: `replay_message` calls `attributable(` and `first_reply(`, the old `.find(|s| !(s.kind == "reaction"` is gone, and the module doc cites the CRs.

**Red first** (`red.log`, at `62d9eefd` plus uncommitted tests and an old-rule stub): 7 failed. The race test reported `got seq 11 at 1797847199995000 us vs t0 1797847200000000 us (t7 - t0 = -5000 us)`, which is D-672 reproduced (t7 < t0).

**Cross-OS:** `linux-CR-192.log` and `windows-CR-192.log` both exit 0 with 31 passed. The Windows run is WSL2 launched from Windows PowerShell (`powershell.exe -> wsl.exe`), as in CR-187. The Windows host has no `link.exe` or `dlltool.exe` on PATH, so its Rust toolchains cannot link.

## Runs
- Host: WSL2 Ubuntu 24.04.4 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2 x86_64`), Docker 29.1.3.
- Commit: all three runs are at `f4a2b5f9` on `factory/432-cr-192-d-672`. That is the fix `23f80536` plus `run.sh`. The base is `origin/main` `62d9eefd`, which includes CR-188.
- Command: `CR192_OUT=evidence/CR-192/run-N bash evidence/CR-192/run.sh "$PWD" > evidence/CR-192/run-N/run.log 2>&1` for N = 1, 2, 3. The folders were renamed afterwards, as the spec requires: run-1 became `failed-1/`, run-2 became `invalid-1/` and run-3 became `invalid-2/`.
- Each run used a fresh `toolaah-cr192` stack under `flock /home/dipen/.toolaah-factory/live-u322.lock`:
  - build exit 0 and `up --wait` exit 0;
  - `ss -ltn | grep -c ':55432 '` printed `0`;
  - at the end, `down exit: 0`, an empty `git status --porcelain -- compose.test.yml`, and no container in `docker compose -p toolaah-cr192 ps -a`.
- The host was shared with other live runs (CR-189 and CR-191 used the same lock between my runs). The 1-min load was about 22 to 25 at the start.

| | failed-1 (run 1) | invalid-1 (run 2) | invalid-2 (run 3) |
|---|---|---|---|
| started | 2026-12-21T01:38:02Z | 2026-12-21T02:43:43Z | 2026-12-21T03:01:04Z |
| QUORUM_LOST (core log) | 0 | 7 | 1 |
| 503 / 504, core log | 0 / 0 | 0 / 0 | 0 / 0 |
| 503 / 504, bridge log | 0 / 0 | 0 / 17 | 0 / 4 |
| core health after the replay | 200 | 200 | 200 |
| valid | **yes** | no (QUORUM_LOST, 504) | no (QUORUM_LOST, 504) |
| replay suite | 42 passed, 1 failed (exit 101) | 36 passed, 7 failed (exit 101) | 39 passed, 4 failed (exit 101) |
| `at_nfr_1_a` p95 / max / n, all | 1066 / 1102 / 24 ms | 1260 / 1380 / 23 ms | 1326 / 1344 / 22 ms |
| Code (deadline 6000 ms) | 520 / 520 / 14 ms | 514 / 514 / 14 ms | 784 / 784 / 14 ms |
| Cloud (deadline 8000 ms) | 1102 / 1102 / 10 ms | 1380 / 1380 / 9 ms | 1344 / 1344 / 8 ms |
| `full golden set wall` (budget 300000 ms) | 27431 ms | 32035 ms | 29935 ms |
| re-allot section | FAIL: trade 122, 338 DONE, 339 NEW | FAIL: trade 58, 154 DONE, 155 NEW | FAIL: trade 80, 223 NEW, 224 NEW |
| `reallot` metric rows ok / `ui_save` rows | 2 / 9 | 1 / 5 | 2 / 6 |

`at_nfr_1_a` and `at_nfr_4_a` (GC-03a asks = 1, CR-188) both passed in the valid run. The corpus has no File-path message with a reply, so no File line is printed.

### Every replay test
| test | failed-1 (valid) | invalid-1 | invalid-2 |
|---|---|---|---|
| `at_nfr_1_a` | ok | ok | ok |
| `at_nfr_4_a` | ok | FAILED | ok |
| `clock_advance_and_set_on_core_and_bridge` | ok | ok | ok |
| `full_golden_set_replays_within_5_min_on_fake_clock` | ok | ok | ok |
| `golden_corpus_has_every_booking_case` | ok | ok | ok |
| `golden_wa_set_wired_replay_harness_p_smoke` | ok | ok | ok |
| `replay_corpus_twice_same_result` | FAILED | FAILED | FAILED |
| `replay_duplicate_webhook_is_idempotent` | ok | FAILED | FAILED |
| `replay_harness_overhead_within_5_20_50_ms` | ok | FAILED | FAILED |
| `replay_missing_ai_fixture_key_fails_closed` | ok | FAILED | FAILED |
| `replay_records_t0_to_t7_per_message` | ok | FAILED | ok |
| `replay_zero_write_cases_write_nothing` | ok | FAILED | ok |
| `harness_alloc_target_fails_closed` | ok | ok | ok |
| `harness_corpus_loader_fails_closed` | ok | ok | ok |
| `harness_cr187_at_nfr_1_a_prints_p95` | ok | ok | ok |
| `harness_cr187_fake_only_timer_2000ms_still_counted` | ok | ok | ok |
| `harness_cr187_fake_step_rule_per_phase` | ok | ok | ok |
| `harness_cr187_mock_provider_800ms_real_wait_counted_once` | ok | ok | ok |
| `harness_cr187_reply_latency_max_edges` | ok | ok | ok |
| `harness_cr187_source_counts_once` | ok | ok | ok |
| `harness_cr187_thresholds_and_config_unchanged` | ok | ok | ok |
| `harness_cr192_earlier_target_after_t0_dropped` | ok | ok | ok |
| `harness_cr192_first_reply_arrival_order` | ok | ok | ok |
| `harness_cr192_late_prev_send_is_not_next_t7` | ok | ok | ok |
| `harness_cr192_late_untargeted_send_before_t0_dropped` | ok | ok | ok |
| `harness_cr192_own_and_untargeted_after_t0_attributable` | ok | ok | ok |
| `harness_cr192_prev_sends_do_not_satisfy_final_wait` | ok | ok | ok |
| `harness_cr192_runner_source_uses_rule` | ok | ok | ok |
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

## Failed and invalid runs (kept, not counted as clean)
- **`failed-1/`** (valid). `replay_corpus_twice_same_result` failed with `GC-03a: run 1 ([], 1, 1, true, true) != run 2 ([], 1, 1, true, false)`. In the second replay, GC-03a's question text was not in its sends. Cause: the final-message wait ends at the 👍 before the question is sent (`defects.md` row 1). Per Requirement 9, a valid failing run breaks the sequence and must be fixed before a new sequence starts. Here the fix is a wait-logic change that this spec rules out, so the job stops and reports.
- **`invalid-1/`** (run 2). QUORUM_LOST 7 (`scheduler: reminders failed: QUORUM_LOST (3001): standby vps not streaming in sync with flush lag <= 50 ms`) and 17 bridge `inbound_failed` lines with `"status":504`. Seven tests failed, mostly with `gowa-stub: timed out`.
- **`invalid-2/`** (run 3). QUORUM_LOST 1 and 4 bridge 504s. Four tests failed, three of them from the degraded stack (`gowa-stub: timed out`, writes 0, a claim stuck IN_PROGRESS).

## Flake analysis (Requirement 7)
- **GC-04a "writes: expected 2, got 1" (`replay_corpus_twice_same_result`): yes, the late-send race can explain it, and the fix covers it.**
  - Under the old code, N24's (the final message's) wait was `satisfied(expect, sends, has_t7)` over every `relevant` send after N24's `last_seq` read. The `expect` is writes 2, eyes, `reply_re` null, so the wait needs one 👀 and `has_result`.
  - N23 stops at its first result send. A late N23 send (a second result, or its 👀 if the ack lagged) that lands after N24's `last_seq` read is in N24's `sends`. It matches by target id N23, which is in `p.msg_ids`, and by the group digits.
  - So one N23 👀 plus one N23 result could meet N24's wait before N24 was claimed or written. `replay_prepared` then ran `alloc_run_after` and `writes_for` early and counted 1 write.
  - With CR-192, N24's `sends` drop every send that targets N23 (rule 1), and drop any send with no target from before N24's t0 (rule 3). N24's 👀 and t7 must now be N24's own. That is pinned by `harness_cr192_prev_sends_do_not_satisfy_final_wait`.
  - In the valid run (two corpus replays), GC-04a matched. The text appears in none of the 3 runs.
- **GC-02e "reply expected but no t7" (`replay_records_t0_to_t7_per_message`): no, the race cannot explain it.**
  - GC-02e is a single-message case, so it has no earlier message of its own. A late send from an earlier case can only add a send to its window, which gives an early (possibly t7 < t0) t7, never a missing one.
  - A missing t7 means no non-👀 relevant send arrived after GC-02e's `last_seq` read before its loop ended. The loop ends once the claim settles and either `satisfied` holds or 50 grace polls pass, or after the 30 s real cap. So the likely cause is a slow or missing ask send from core or the bridge. For example, outbox delivery stalls while core is unhealthy. This job's own `invalid-1/` and `invalid-2/` show that kind of delay alongside QUORUM_LOST and 504s (`gowa-stub: timed out`, `claim stuck IN_PROGRESS`).
  - CR-192 does not make this worse. Rule 3 keeps a send with no target at or after t0, so GC-02e's group ask (which may not quote the message) is still taken as t7 (`harness_cr192_own_and_untargeted_after_t0_attributable`).
  - The text appears in none of the 3 runs. `points out of order` (D-672) also appears in none of the 3 runs.

## Files
- `run.sh`: the run script, a copy of `evidence/CR-187/run.sh`. The header lists the changes.
- `failed-1/`, `invalid-1/`, `invalid-2/`: `run.log` and the four container logs for each run. `toolaah-ai-adapter.log` is empty, as in CR-187.
- `red.log`: the red run.
- `linux-CR-192.log` and `windows-CR-192.log`: the unit-test runs.
- `defects.md`: the failures in the valid run, the named flakes, and the owners.
