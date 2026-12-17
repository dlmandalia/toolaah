# CR-176 (D-656): WA top-ups, bare-number asks, M20 asks from WA and the MCX fix, live U3.01 replay

## Run
- Commit: `70d072cb` on `factory/416-cr-176-d-656` (base `29a1e69d`; `origin/main` was at `a6dc7279` during the run, a CR-172 merge that touches no owned path).
- Host: WSL2 Ubuntu 24.04 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2`), Docker 29.1.3. Started 2026-12-17T09:42:48Z.
- Command: `bash evidence/CR-176/run.sh 2>&1 | tee evidence/CR-176/run.log` (`run.log`). The script is `evidence/CR-175/run.sh` with the project, lock variables and output folder renamed, plus an `asks` column in the per-message table and an ask payload summary. It:
  - takes `flock /home/dipen/.toolaah-factory/live-u322.lock`;
  - runs `bash tests/stack-secrets.sh` and `bash deploy/images/test/build.sh` (build exit 0);
  - edits `compose.test.yml` for the run only: `name: toolaah-cr176`, and the two lines that publish `127.0.0.1:55432` removed. `ss -ltn | grep -c ':55432 '` printed `0`;
  - runs `docker compose -p toolaah-cr176 -f compose.test.yml --profile full up -d --wait` (exit 0);
  - adds `ai.chain.wa_intent` = `[{"provider":"mock","cap_ms":null}]` as Settings version 1 and restarts core, as CR-175 did, so the CR-175 cloud cases run the same way.
- **Wired tests on the quorum Postgres.** `TOOLAAH_REQUIRE_PG=1 cargo test --locked -p toolaah-core-bin --test wire_wa_flow --test wa_intent_codec` ran against the scratch `toolaah-postgres` (its `vps` sync standby gives `Db::tx` its quorum), as the superuser, URL masked. Result: 7 passed and 18 passed, `SKIP db lines: 0`. The 18 include the six `cr176_*` cases.
- **Replay.** `cargo test -p toolaah-e2e replay -- --include-ignored --test-threads=1`: 24 passed and 5 failed (`replay e2e exit: 101`, as in CR-175). The failures are under Regression check.
- **Logs and teardown.** The core, bridge, ai-adapter and stub logs were captured before `docker compose -p toolaah-cr176 ... down -v` (`down exit: 0`). `git checkout -- compose.test.yml` then ran from the trap, `git status --porcelain -- compose.test.yml` printed nothing, and `docker compose -p toolaah-cr176 ps -a` listed no container.

## The cases of this job
A case passes when `at_nfr_4_a` does not name it; a failure line names every field that missed its `expect`. In this run `at_nfr_4_a` names only GC-01a, GC-01i and GC-03a. Counts below are from the per-message table in `run.log` (6 full-corpus runs per message) and the ask queries.

| Case | `expect` | Result | What the run shows |
|---|---|---|---|
| GC-01h | writes 0, asks 1, MCX/net reply, eyes | **PASS** | `149450`: claim DONE 200, 0 trades, 0 👍, 6 replies `Q-nnn MCX or net?`, **asks 6** (1 per run, `ambiguous`, payload `{"reason":"bare_number","readings":["mcx","net"]}`) |
| GC-02b | writes 2, asks 0, eyes | **PASS** | M1 opener: 6 trades, 6 👍. M2 `10 more` quoting M1: 6 trades (1 per run, the new 10-peti trade), 6 👍, 0 replies, 0 asks |
| GC-02c | writes 1, asks 0, `already 6`, eyes | **PASS** | M2 `Total 6`: 0 trades, 0 👍, 6 replies `Already 6 peti booked. No change made.`, 0 asks |
| GC-02d | writes 1, asks 0, `already 6`, eyes | **PASS** | M2 `Total 5`: 0 trades, 0 👍, 6 replies `Already 6 peti booked. No change made.`, 0 asks |
| GC-02e | writes 0, asks 1, eyes | **PASS** | `Total 10` with no quote: 0 trades, 6 replies `Q-nnn Which booking is this for? ...`, **asks 6** (payload `{"reason":"top_up_target"}`) |
| GC-04b | writes 2, asks 1, `fix_applied` false, eyes | **PASS** | Not in the per-message table, which stops at the first `seed_bars` case (GC-04a). The ask query shows **7 `fix_target` asks**, one per replay of GC-04b M3, each with its own claim key and the two opener ids as candidates (for example `{"reason":"fix_target","candidates":["13","14"]}`); 7 replies `Q-nnn Which booking is this MCX fix for? ...`. No `trade.fix` write |

Two CR-175 rows close with this job:

| Case | CR-175 defect | Result | What the run shows |
|---|---|---|---|
| GC-01e | row 3 (no ask, no eyes) | **PASS** | `PURCHASE\nJJPL 1 PETI 150169` is a bare number: 0 trades, 6 replies `Q-nnn MCX or net?`, asks 6 |
| GC-03b | row 5 (fix refused) | **PASS** | M2 `Mcx price 159320` quoting M1: claim DONE 200, 6 👍 (the fix applied), 0 replies |

Eyes: the 202 ack is `eyes: true` for every top-up, bare number and fix; `at_nfr_4_a` checks it and names none of these cases. The wired `cr176_*` tests assert the same ack.

Ask totals after the run: 31 `ambiguous` asks (16 `bare_number`, 8 `top_up_target`, 7 `fix_target`), every one with a distinct claim key, so no message opened two asks. 30 were `EXPIRED` and 1 `OPEN` at the end of the run: the M20 expiry ran on the advancing fake clock. No other ask kind was opened.

## Regression check
- GC-01b, 01c, 01d, 01f, 01g, 02a and 04a are not in the `at_nfr_4_a` failure list, so they still meet their `expect`, as in CR-175.
- `replay_zero_write_cases_write_nothing`, `replay_corpus_twice_same_result` and `full_golden_set_replays_within_5_min_on_fake_clock`: ok.
- Failing tests (see `defects.md`):
  - `at_nfr_4_a`: GC-01a, GC-01i, GC-03a. These are CR-175 defect rows 1, 4 and 2, all outside this job (parser and non-peti bookings). In CR-175 the list had 11 cases; the 8 above now pass.
  - `golden_wa_set_wired_replay_harness_p_smoke` and `replay_duplicate_webhook_is_idempotent`: both stop on GC-01a, as in CR-175.
  - `replay_records_t0_to_t7_per_message`: in CR-175 it stopped on "GC-01e: reply expected but no t7". GC-01e now replies, so the test reaches its next check and fails there: `metric_latency gained 0 row(s) for 24 replied message(s)`. No product code writes `metric_latency` (CR-173 defect (a)).
  - `at_nfr_1_a`: NFR-1 reply p95 9676 ms > 8000 ms, the CR-175 row 9 clock skew (9692 ms there).
- Reactions on replay messages: 👀 28 (as in CR-175) and 👍 105 (84 in CR-175). The per-message table shows the new 👍 on GC-02b M2 (`10 more`) and GC-03b M2 (the fix), 6 each.
- `outbox` replies containing "repeat of an earlier trade": 0.

## Files
- `run.sh`: the run script.
- `run.log`: the full run output.
- `toolaah-core.log`, `toolaah-wa-bridge.log`, `toolaah-ai-adapter.log` (empty: the ai-adapter logs nothing, as in CR-175), `toolaah-gowa-stub.log`: container logs captured before `down -v`.
- `defects.md`: what still fails, and why it is outside this job.
