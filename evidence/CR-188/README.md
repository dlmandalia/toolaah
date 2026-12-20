# CR-188 (D-668): FR-68 premium ask for a WA booking saved INCOMPLETE awaiting premium, live U3.01 replay

## Run
- Commit: `b8818b53` on `factory/428-cr-188-d-668` (`origin/main` was `27b4a8b8` at run time).
- Host: WSL2 Ubuntu 24.04.4 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2`), Docker 29.1.3. Started 2026-12-20T23:13:10Z.
- Command: `flock /home/dipen/.toolaah-factory/live-u322.lock bash evidence/CR-188/run.sh <worktree>` (output in `run.log`). The script is `evidence/CR-178/run.sh` with these changes:
  - the project (`toolaah-cr188`), lock variables (`CR188_LOCKED`) and output folder (`CR188_OUT`) are renamed;
  - the target-case trade table covers GC-03a only;
  - two queries are added: the premium asks with their question reply, and a premium-ask/trade count.

  It:
  - runs `bash tests/stack-secrets.sh` and `bash deploy/images/test/build.sh` (build exit 0);
  - edits `compose.test.yml` for the run only: `name: toolaah-cr188`, with the two lines that publish `127.0.0.1:55432` removed. `ss -ltn | grep -c ':55432 '` printed `0`;
  - runs `docker compose -p toolaah-cr188 -f compose.test.yml --profile full up -d --wait` (exit 0);
  - adds `ai.chain.wa_intent` = `[{"provider":"mock","cap_ms":null}]` as Settings version 1 and restarts core, as CR-176 and CR-178 did.
- **Wired tests on the quorum Postgres.** `TOOLAAH_REQUIRE_PG=1 cargo test --locked -p toolaah-core-bin --test wire_wa_flow --test wa_intent_codec`: 7 passed and 18 passed, `SKIP db lines: 0`, `wire tests exit: 0`.
- **Replay.** `cargo test -p toolaah-e2e replay -- --include-ignored --test-threads=1`: 27 passed and 2 failed (`replay e2e exit: 101`). CR-178 had 26 passed and 3 failed. The failures are listed under Remaining failures.
- **Core stayed healthy.** `toolaah-core.log` has no `QUORUM_LOST` line. The only lines with `503` are the 16 startup `WARN port ... not wired in the test stack; placeholder answers 503` lines, the same 16 as in CR-178. The bridge log has no 503. All 198 replay claims are `DONE` (`DONE 200` in every per-message row).
- **Logs and teardown.** The core, bridge, ai-adapter and stub logs were captured before `docker compose -p toolaah-cr188 ... down -v` (`down exit: 0`). Then the trap ran `git checkout -- compose.test.yml`, `git status --porcelain -- compose.test.yml` printed nothing, and `docker compose -p toolaah-cr188 ps -a` listed no container.

### Earlier attempt (kept, not counted)
- `invalid-1/` (22:08Z, same commit `b8818b53`): core logged `QUORUM_LOST (3001): standby vps not streaming in sync with flush lag <= 50 ms` 4 times (from `scheduler: reminders failed`). In that run `replay_corpus_twice_same_result` failed with `replaying GC-01g: gowa-stub: timed out`, and the wired `cr166_reply_settles_only_the_ask_whose_question_it_quotes` failed with `claim not DONE`. Both pass in CR-178 and in the counted run. The issue says such a run is invalid, so it was re-run. Its GC-03a result was the same as in the counted run (6 asks over 6 runs).

## Ask kind
The ask is kind **`ambiguous`** (the existing `AskKind::Ambiguous`), with payload `{"reason":"premium","trade_id":<id>,"trade_ref":"<ref>"}`. The `SettlePrem` stand-in is not used. The reasons:
- The contract `AskKind` (`Alias, Merge, Gst, Unit, Ambiguous, Do, File, Dup`) has no premium kind, and `contracts/**` is read-only. `OpenAnswer::open` (`kind_str`) only accepts those 8 kinds.
- `settle_prem` is the M38 qty-cut ask. M38 reads its payload as a qty cut (trade version, cut qty, sell net, sender) and returns INTERNAL on anything else. A premium reply to such an ask would be routed into `SettleService::confirm`.
- `ambiguous` is the one existing kind for a free-form question, and the CR-176 bare-number and top-up/fix asks already use it. The `reason` field tells the asks apart.

The ask has no side effects. Only `Asks::open` (one `ask` row) and one `wa_reply` outbox row are written. A reply to the question takes the existing answer path, finds no `settle_prem` ask, and is chat.

## GC-03a outcome
`at_nfr_4_a` **passes**. In CR-178 it failed with exactly one line, `GC-03a: asks: expected 1, got 0`, and it names no case now. From the per-message table in `run.log` (6 full-corpus runs):

| Case | `expect` | Writes (per run) | Asks (per run) | 👍 (per run) | Replies (per run) | Result |
|---|---|---|---|---|---|---|
| GC-03a | writes 1, asks 1, eyes | 1 (6 trades / 6 runs) | **1** (6 asks / 6 runs) | 1 | 1: `Q-nnn Premium for CHINTAMANI, 7 peti?` | **PASS** |

- **Trade.** All 6 runs wrote the same trade: sell, silver, qty 2100000 `kg` (210 kg), `qty_packages` 7, `FIXED_MCX`, `mcx_paise` 16953600, `premium_paise` null, `INCOMPLETE`, `OPEN_UNPRICED`, `tds_rate_bp` 10. Each claim is DONE 200. This is the same trade as CR-178, so the ask did not change it. The party name in the question is the seed party's `display_name` (`CHINTAMANI`).
- **Premium asks.** The premium-ask query found 7 `ambiguous` asks with reason `premium`: 6 from the full-corpus runs and 1 from a single-case test outside the table. They have 7 distinct claim keys and name 7 distinct trades, one per awaiting-premium WA trade (`awaiting_wa_trades` 7). All are `EXPIRED` after the run, because the harness advances the fake clock.
- **`changed_after_ask` is not a real change.** That column reads 7 because it also counts `version <> 1`. M12 reallot (CR-185) bumps the trade version when it sets `reallot_state = DONE`. The trade table above shows each trade still `INCOMPLETE`, `OPEN_UNPRICED`, premium null.
- **Duplicates.** `replay_duplicate_webhook_is_idempotent` passed.

## Cases that passed before
- `evidence/CR-178/README.md` reports these cases as PASS: GC-01a, 01i, 01h, 02b, 02c, 02d, 02e, 04b, 01e and 03b. `at_nfr_4_a` names none of them, and none of the other cases.
- Their rows in the per-message table match CR-178: the same trades, 👍, replies and asks per message. Only GC-03a gained its 1 reply and 1 ask per run.
- Totals:
  - Asks other than premium: 31 `ambiguous` (16 `bare_number`, 8 `top_up_target`, 7 `fix_target`), the same as CR-178.
  - Reactions on replay messages: 👀 28 and 👍 128, the same as CR-178.
  - Outbox replies with "repeat of an earlier trade": 0.
  - `ai-adapter extract` lines: 52 ok and 1 `AI_EXHAUSTED`. The `AI_EXHAUSTED` one is from `replay_missing_ai_fixture_key_fails_closed`, which passed, as in CR-178.
- Every replay test that passed in CR-178 passed here: `replay_zero_write_cases_write_nothing`, `replay_corpus_twice_same_result`, `full_golden_set_replays_within_5_min_on_fake_clock`, `golden_wa_set_wired_replay_harness_p_smoke`, `replay_duplicate_webhook_is_idempotent` and the harness unit tests. `at_nfr_4_a` is newly passing.

## Remaining failures
- **`at_nfr_1_a`: fails. CR-187 owns it.** Log line: `NFR-1 reply p95 9651 ms > 8000 ms` (CR-178: 9529 ms). It is the known clock skew: the mock ai-adapter waits on real time while the harness adds advanced fake time.
- **`replay_records_t0_to_t7_per_message`: fails.** Log line: `GC-04a RPL66318F3C05E0F12DC27N24: points out of order`.
  - This test also failed in CR-178 (`metric_latency gained 0 row(s) for 24 replied message(s)`), so it is not a case that passed before.
  - It passed in `invalid-1/` at the same commit.
  - GC-04a is a priced booking that opens no premium ask, and its per-message counts match CR-178.
  - The failing check is the harness's own t0..t7 ordering on a loaded host, not a product write. See `defects.md` row (f).

## Files
- `run.sh`: the run script.
- `run.log`: the full output of the counted run.
- `toolaah-core.log`, `toolaah-wa-bridge.log`, `toolaah-ai-adapter.log` (empty: the ai-adapter logs nothing, as in CR-176 and CR-178) and `toolaah-gowa-stub.log`: container logs captured before `down -v`.
- `invalid-1/`: the QUORUM_LOST attempt above, with its run log and container logs.
- `defects.md`: what is still open, and who owns it.
