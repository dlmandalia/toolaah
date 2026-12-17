# CR-178 (D-658): trailing delivery phrase, bare `price`, unit-form bookings in PetiDeal, live U3.01 replay

## Run
- Commit: `31d9b959` on `factory/418-cr-178-d-658` (base `origin/main` `b4adafd2`).
- Host: WSL2 Ubuntu 24.04.4 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2`), Docker 29.1.3. Started 2026-12-17T19:40:13Z.
- Command: `flock /home/dipen/.toolaah-factory/live-u322.lock bash evidence/CR-178/run.sh <worktree>` (output in `run.log`). The script is `evidence/CR-176/run.sh` with the project (`toolaah-cr178`), lock variables (`CR178_LOCKED`) and output folder (`CR178_OUT`) renamed, plus one more query: the trade fields that GC-01a, GC-01i and GC-03a wrote. It:
  - runs `bash tests/stack-secrets.sh` and `bash deploy/images/test/build.sh` (build exit 0);
  - edits `compose.test.yml` for the run only: `name: toolaah-cr178`, with the two lines that publish `127.0.0.1:55432` removed. `ss -ltn | grep -c ':55432 '` printed `0`;
  - runs `docker compose -p toolaah-cr178 -f compose.test.yml --profile full up -d --wait` (exit 0);
  - adds `ai.chain.wa_intent` = `[{"provider":"mock","cap_ms":null}]` as Settings version 1 and restarts core, as CR-175 and CR-176 did.
- **Wired tests on the quorum Postgres.** `TOOLAAH_REQUIRE_PG=1 cargo test --locked -p toolaah-core-bin --test wire_wa_flow --test wa_intent_codec`: 7 passed and 18 passed, `SKIP db lines: 0`.
- **Replay.** `cargo test -p toolaah-e2e replay -- --include-ignored --test-threads=1`: 26 passed and 3 failed (`replay e2e exit: 101`). CR-176 had 24 passed and 5 failed. The failures are listed under Regression check.
- **Core stayed healthy.** `toolaah-core.log` has no `QUORUM_LOST` line, and every replay message's claim is `DONE` (198 claims, `DONE 200` in every per-message row).
- **Logs and teardown.** The core, bridge, ai-adapter and stub logs were captured before `docker compose -p toolaah-cr178 ... down -v` (`down exit: 0`). Then `git checkout -- compose.test.yml` ran from the trap, `git status --porcelain -- compose.test.yml` printed nothing, and `docker compose -p toolaah-cr178 ps -a` listed no container.

### Earlier attempts (kept, not counted)
- `invalid-1/` (18:39Z, `c13aad95`) and `invalid-2/` (18:57Z, `c13aad95`): core logged `QUORUM_LOST (3001): standby vps not streaming in sync` (6 and 10 lines). The bridge got 504s and DEADLINE polls, and `replay_corpus_twice_same_result` failed on cases that pass in a healthy run. `invalid-2` also lost core health (`health check returned status 503`). Both are invalid and are not reported as passes.
- `superseded-3/` (19:33Z, `c13aad95`): a healthy run with the same result (`at_nfr_4_a` named only `GC-03a: asks: expected 1, got 0`). It was re-run at `31d9b959` only to add the target-case trade query.

## The cases of this job
A case passes when `at_nfr_4_a` does not name it. In this run, `at_nfr_4_a` failed with exactly one line: `GC-03a: asks: expected 1, got 0`. The counts come from the per-message table in `run.log` (6 full-corpus runs per message). The trade fields come from the CR-178 target-case query.

| Case | `expect` | Writes (per run) | Asks (per run) | Result | Trade fields (all 6 runs alike) |
|---|---|---|---|---|---|
| GC-01a | writes 1, asks 0, eyes | 1 (6 trades / 6 runs) | 0 | **PASS** | sell, silver, qty 600000 `kg` (60 kg), `qty_packages` 2, `UNFIXED_MCX_LATER`, `premium_paise` -110000, mcx null, `OPEN_UNPRICED`, `tds_rate_bp` 10. Claim DONE 200, 6 👍, 0 replies (CR-176: DONE 422, 0 trades) |
| GC-01i | writes 1, asks 0, eyes | 1 (6 trades / 6 runs) | 0 | **PASS** | buy, gold, qty 30000000 `g` (3000 g), `qty_packages` null, `OUTRIGHT`, `gst_incl_price_paise` 1449650 (14496.50/g), `OPEN_PRICED`, `tds_rate_bp` 5 (0.05%). Claim DONE 200, 0 replies (CR-176: DONE 422, 0 trades) |
| GC-03a | writes 1, asks 1, eyes | 1 (6 trades / 6 runs) | **0** | **writes met, asks unmet** | sell, silver, qty 2100000 `kg` (210 kg), `qty_packages` 7, `FIXED_MCX`, `mcx_paise` 16953600, `premium_paise` null, trade_type `INCOMPLETE`, `OPEN_UNPRICED`. Claim DONE 200, 6 👍, 0 replies. No ask was opened: see `defects.md` row 1 |

`promised_date` is null for all three cases, as the spec says (storing `delivery_hint` is out of scope).

## Cases that passed before
The cases that `evidence/CR-176/README.md` reports as PASS are GC-01h, 02b, 02c, 02d, 02e, 04b, 01e and 03b. `at_nfr_4_a` names none of them, and none of GC-01b, 01c, 01d, 01f, 01g, 02a or 04a. Their rows in the per-message table match CR-176: the same trades, 👍, replies and asks per message.

## Regression check
- These passed: `replay_zero_write_cases_write_nothing`, `replay_corpus_twice_same_result`, `full_golden_set_replays_within_5_min_on_fake_clock`, and now `golden_wa_set_wired_replay_harness_p_smoke` and `replay_duplicate_webhook_is_idempotent`. In CR-176 the last two stopped on GC-01a.
- Still failing (see `defects.md`):
  - `at_nfr_4_a`: GC-03a asks only.
  - `replay_records_t0_to_t7_per_message`: `metric_latency gained 0 row(s) for 24 replied message(s)`, the same as CR-176 row 4.
  - `at_nfr_1_a`: NFR-1 reply p95 9529 ms > 8000 ms, the same clock skew as CR-176 row 6 (9676 ms).
- Asks after the run: 31 `ambiguous` (16 `bare_number`, 8 `top_up_target`, 7 `fix_target`), the same totals as CR-176. Each has a distinct claim key.
- Reactions on replay messages: 👀 28 (the same as CR-176) and 👍 128 (CR-176: 105). Of the 23 extra 👍, the per-message table shows 18: 6 each on GC-01a, GC-03a and GC-01i (12 there, against 6 in CR-176). The other 5 are on messages outside that table, which counts full-corpus runs only. The likely source is the tests that used to stop on GC-01a and now go further (`golden_wa_set_wired_replay_harness_p_smoke`, `replay_duplicate_webhook_is_idempotent`), but the run does not break this down.
- `outbox` replies containing "repeat of an earlier trade": 0.
- `ai-adapter extract` lines: 52 ok and 1 `AI_EXHAUSTED`. The same single `AI_EXHAUSTED` is in CR-176's core log, from `replay_missing_ai_fixture_key_fails_closed`, which passed.

## Files
- `run.sh`: the run script.
- `run.log`: the full output of the counted run.
- `toolaah-core.log`, `toolaah-wa-bridge.log`, `toolaah-ai-adapter.log` (empty: the ai-adapter logs nothing, as in CR-175 and CR-176), `toolaah-gowa-stub.log`: container logs captured before `down -v`.
- `invalid-1/`, `invalid-2/`, `superseded-3/`: the earlier attempts above, each with its run log and container logs.
- `defects.md`: what still fails, and who owns it.
