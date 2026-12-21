# CR-192 (D-672): the replay runner credits a message only with its own sends. Live U3.01: three consecutive clean runs

## Status
- **Done:** the attribution fix in `tests/e2e/replay/runner.rs` and the `harness_cr192_*` tests (red, then green). There are logs for Linux and for Windows. `run.sh` has the reallot insert dropped.
- **Feedback 1 (ruling, Lakshmana, 21 Dec 2026):** the one valid first-sequence run (`failed-1/`) failed on GC-03a because the final-message wait ended at the 👍 before the premium question was sent (`defects.md` row 1). The ruling allows a stricter final-message wait. `replay_message` now ends a settled wait on `satisfied(..) && ask_sent(..)`: a final message with `expect.asks > 0` and `reply_re` null also needs an attributable text send. The body of `satisfied` is unchanged.
- **Three consecutive clean live runs** (`run-1/`, `run-2/`, `run-3/`) on `2d8d9320`, which merges `origin/main` `9c2557a4` (CR-189 and CR-191). Each run: replay `cargo test` exit 0, 44 passed / 0 failed, QUORUM_LOST 0, 503/504 0 in the core and bridge logs, re-allot section ok.

## Change
- **`attributable(s, current_id, earlier_ids, t0_micros)`** is a pure function in `runner.rs`. Its rules, in order:
  1. A send whose `target_msg_id()` is an earlier message id of the case is dropped (false).
  2. A send that targets the current message is kept (true).
  3. Any other send is kept only if `received_at_micros >= t0_micros`.
- **`first_reply(sends, current_id, earlier_ids, t0_micros)`** returns the first attributable send in arrival order that is not a 👀 reaction.
- **`Runner::replay_message`** now gets `earlier = &p.msg_ids[..i]` from `replay_prepared`. Each poll's sends are filtered by `relevant(s, p)`, then by `attributable(s, id, earlier, t0)`. t7 comes from `first_reply`. `satisfied` receives only the attributable subset. `fake_advance_ms` is still set on the poll that first sees t7, and the CR-187 step rule is unchanged.
- **Unchanged:** `out.sends`, the DB counts, `check()` and `comparable()` are still case-wide and filtered by `relevant` only. `relevant`, `check`, `Config::default`, `is_ordered`, every threshold and budget, and every golden case are unchanged. `satisfied` became `pub`, and its body is unchanged (feedback 1 adds its condition in the caller). `tests.rs` only has additions. `timing.rs`, `corpus.rs`, `stub.rs` and `tests/golden` are untouched.
- **Feedback 1: `ask_sent(expect, sends)`** is a pure function in `runner.rs`. It is true unless `expect` is a final message's with `asks > 0` and `reply_re` null; then it needs a `text` send among `sends`, which are the attributable ones. In `replay_message` the settled branch now ends the wait on `satisfied(expect, &sends, has_t7) && ask_sent(expect, &sends)` (or when the 50 grace polls run out, as before). This only makes the wait stricter. It is not the out-of-scope "wait option": a non-final message (`expect` None) is unchanged.
- **Module doc:** the `runner.rs` module doc has a new CR-192 / D-672 paragraph, which also states the `ask_sent` condition. The CR-170 and CR-187 paragraphs are kept.

### Why drop, not wait
A non-final message has no `expect`, so "every send it should produce" is not defined for it. Waiting would need a new expectation per message, or a fixed extra wait, and both change the timing and the 5 min budget. Dropping is exact and costs nothing:
- A send that quotes an earlier message is never this message's.
- A send with no target that arrives before t0 cannot be this message's, because t0 is when this message's webhook was posted.

A send with no target that arrives at or after t0 is still accepted. Group asks may not quote the message, and GC-02e-style cases would lose their t7 otherwise.

## Unit tests (no stack)
`cargo test -p toolaah-e2e replay::tests::harness_ -- --test-threads=1`: 32 passed. That is the 24 existing tests, including every `harness_cr187_*` test, plus 8 `harness_cr192_*` tests:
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
- `harness_cr192_final_ask_waits_for_text_send` (feedback 1): with a GC-03a `expect` (writes 1, asks 1, 👀, `reply_re` null), 👀 + 👍 meet `satisfied` but not `satisfied && ask_sent`. A `PREV` text send does not end the wait. `CUR`'s own ask (quoting nothing, or quoting `CUR`) does. With asks 0, a `reply_re`, or a non-final message, `ask_sent` adds nothing. `replay_message` contains `satisfied(expect, &sends, timing.t[7].is_some()) && ask_sent(expect, &sends)`.
- `harness_cr192_runner_source_uses_rule`: `replay_message` calls `attributable(` and `first_reply(`, the old `.find(|s| !(s.kind == "reaction"` is gone, and the module doc cites the CRs.

**Red first** (`red.log`, at `62d9eefd` plus uncommitted tests and an old-rule stub): 7 failed. The race test reported `got seq 11 at 1797847199995000 us vs t0 1797847200000000 us (t7 - t0 = -5000 us)`, which is D-672 reproduced (t7 < t0). Feedback 1 (`red-feedback-1.log`, at `ad8aef9d` plus the new test and an `ask_sent` stub returning true): `harness_cr192_final_ask_waits_for_text_send` failed with `asks 1, reply_re null: the wait must not end at the 👍`.

**Cross-OS:** `linux-CR-192.log` and `windows-CR-192.log` both exit 0 with 32 passed, at `2d8d9320`. The Windows run is WSL2 launched from Windows PowerShell (`powershell.exe -> wsl.exe`), as in CR-187. The Windows host has no `link.exe` or `dlltool.exe` on PATH, so its Rust toolchains cannot link.

## Runs (the clean sequence, after feedback 1)
- Host: WSL2 Ubuntu 24.04.4 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2 x86_64`), Docker 29.1.3. Quiet: no other `toolaah-*` live stack ran; the 1-min load was about 2 to 4.
- Commit: all three runs are at `2d8d9320` on `factory/432-cr-192-d-672`: the fix, `run.sh`, the merge of `origin/main` `9c2557a4` (`ad8aef9d`, includes CR-189 and CR-191) and the feedback-1 `ask_sent` change.
- Command: `CR192_OUT=evidence/CR-192/run-N bash evidence/CR-192/run.sh "$PWD" > evidence/CR-192/run-N/run.log 2>&1` for N = 1, 2, 3, one after the other, each on a fresh `toolaah-cr192` stack under `flock /home/dipen/.toolaah-factory/live-u322.lock`. Each run: build exit 0, `up --wait` exit 0, `ss -ltn | grep -c ':55432 '` = 0, and at the end `down exit: 0`, an empty `git status --porcelain -- compose.test.yml`, and no container in `docker compose -p toolaah-cr192 ps -a`.
- No run was invalid, so no `invalid-N/` was added in this sequence.

| | run-1 | run-2 | run-3 |
|---|---|---|---|
| started | 2026-12-21T05:01:14Z | 2026-12-21T05:14:01Z | 2026-12-21T05:19:20Z |
| QUORUM_LOST (core log) | 0 | 0 | 0 |
| 503 / 504, core log | 0 / 0 | 0 / 0 | 0 / 0 |
| 503 / 504, bridge log | 0 / 0 | 0 / 0 | 0 / 0 |
| core health after the replay | 200 | 200 | 200 |
| valid / clean | yes / **yes** | yes / **yes** | yes / **yes** |
| replay suite | 44 passed, 0 failed (exit 0), 222.54 s | 44 passed, 0 failed (exit 0), 224.35 s | 44 passed, 0 failed (exit 0), 220.26 s |
| `at_nfr_1_a` p95 / max / n, all | 1076 / 1097 / 24 ms | 1158 / 1226 / 24 ms | 1104 / 1172 / 24 ms |
| Code (deadline 6000 ms) | 516 / 516 / 14 ms | 507 / 507 / 14 ms | 505 / 505 / 14 ms |
| Cloud (deadline 8000 ms) | 1097 / 1097 / 10 ms | 1226 / 1226 / 10 ms | 1172 / 1172 / 10 ms |
| `full golden set wall` (budget 300000 ms) | 24908 ms | 26401 ms | 26404 ms |
| re-allot section | ok: trade 122, 338 DONE (v1), 339 DONE (v2), after 1 advance | ok: trade 122, 338 DONE, 339 DONE, after 1 advance | ok: trade 122, 338 DONE, 339 DONE, after 1 advance |
| `reallot` metric rows ok with all six points / `ui_save` rows | 7 / 9 | 7 / 9 | 7 / 9 |
| `result:` line | PASS | PASS | PASS |

`at_nfr_1_a`, `at_nfr_4_a` (GC-03a asks = 1, CR-188), `replay_records_t0_to_t7_per_message` and `replay_corpus_twice_same_result` are `ok` in all three. `points out of order`, `reply expected but no t7` and `writes: expected 2, got 1` appear 0 times in each `run.log`. The corpus has no File-path message with a reply, so no File line is printed. The save's own reallot rows reached DONE in every run, so the re-allot follow-up from `defects.md` row 2 did not recur. `metric_latency` after the replay still shows 8 `reallot` `error` outcomes per run (and 114 `noop`, 6 `ok`); that is reported, not a test check.

### Every replay test (clean sequence)
All 44 replay tests are `ok` in run-1, run-2 and run-3 (the three sorted `test ... ok` lists are identical): `at_nfr_1_a`, `at_nfr_4_a`, `clock_advance_and_set_on_core_and_bridge`, `full_golden_set_replays_within_5_min_on_fake_clock`, `golden_corpus_has_every_booking_case`, `golden_wa_set_wired_replay_harness_p_smoke`, `replay_corpus_twice_same_result`, `replay_duplicate_webhook_is_idempotent`, `replay_harness_overhead_within_5_20_50_ms`, `replay_missing_ai_fixture_key_fails_closed`, `replay_records_t0_to_t7_per_message`, `replay_zero_write_cases_write_nothing`, and the 32 `harness_*` tests listed above (including `harness_cr192_final_ask_waits_for_text_send`).

## First sequence (at `f4a2b5f9`, kept, not counted)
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

### Every replay test (first sequence)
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
- **`failed-1/`** (valid). `replay_corpus_twice_same_result` failed with `GC-03a: run 1 ([], 1, 1, true, true) != run 2 ([], 1, 1, true, false)`. In the second replay, GC-03a's question text was not in its sends. Cause: the final-message wait ended at the 👍 before the question was sent (`defects.md` row 1). Per Requirement 9 the cause is inside `tests/e2e/replay/**`, so after the feedback-1 ruling it was fixed there (`ask_sent`) and a new sequence of three was started on `2d8d9320`: `run-1/` to `run-3/`, all clean.
- **`invalid-1/`** (run 2). QUORUM_LOST 7 (`scheduler: reminders failed: QUORUM_LOST (3001): standby vps not streaming in sync with flush lag <= 50 ms`) and 17 bridge `inbound_failed` lines with `"status":504`. Seven tests failed, mostly with `gowa-stub: timed out`.
- **`invalid-2/`** (run 3). QUORUM_LOST 1 and 4 bridge 504s. Four tests failed, three of them from the degraded stack (`gowa-stub: timed out`, writes 0, a claim stuck IN_PROGRESS).

## Flake analysis (Requirement 7)
In the clean sequence (`run-1/` to `run-3/`), GC-04a `writes: expected 2, got 1`, GC-02e `reply expected but no t7` and `points out of order` each appear 0 of 3 times.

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
- `run-1/`, `run-2/`, `run-3/`: the clean sequence. `failed-1/`, `invalid-1/`, `invalid-2/`: the first sequence. Each holds `run.log` and the four container logs. `toolaah-ai-adapter.log` is empty, as in CR-187.
- `red.log`: the red run of the attribution rule. `red-feedback-1.log`: the red run of the feedback-1 wait condition.
- `linux-CR-192.log` and `windows-CR-192.log`: the unit-test runs.
- `defects.md`: the failures in the valid runs, the named flakes, and the owners.
