# CR-175 (D-655): WA InboundFlow AI fallback, live U3.01 replay

## Run
- Commit: `b5312308` on `factory/415-cr-175-d-655` (base `origin/main` `60797edf`; `origin/main` was at `689cb90e` during the run, with no change to an owned path).
- Host: WSL2 Ubuntu 24.04 on the Windows PC (`Linux 6.6.87.2-microsoft-standard-WSL2`), Docker 29.1.3. Started 2026-12-17T08:16:56Z.
- Command: `bash evidence/CR-175/run.sh 2>&1 | tee evidence/CR-175/run.log` (`run.log`). The script:
  - takes `flock /home/dipen/.toolaah-factory/live-u322.lock`;
  - runs `bash tests/stack-secrets.sh` and `bash deploy/images/test/build.sh`;
  - edits `compose.test.yml` for the run only: `name: toolaah-cr175`, and the two lines that publish `127.0.0.1:55432` removed. `ss -ltn | grep -c ':55432 '` printed `0`;
  - runs `docker compose -p toolaah-cr175 -f compose.test.yml --profile full up -d --wait`.
- **Chain setting.** Before the replay, `ai.chain.wa_intent` was added as Settings version 1 on the scratch DB through `docker compose exec -T toolaah-postgres psql -U postgres -d toolaah_test`:
  ```sql
  insert into setting (key, ver, value, set_by)
  select 'ai.chain.wa_intent', coalesce(max(ver), 0) + 1, '[{"provider":"mock","cap_ms":null}]'::jsonb, 'system'
  from setting where key = 'ai.chain.wa_intent' returning key, ver, value
  ```
  It returned `ai.chain.wa_intent | 1 | [{"cap_ms": null, "provider": "mock"}]`. Core reads Settings when it wires up, so `toolaah-core` was then restarted and waited on until healthy. The replay seed restarted core again when it added `fr60_bullion_jid` v2. The setting is still there after the run (`run.log`, "Settings and seed parties after the run").
- **Wired tests on the quorum Postgres.** `TOOLAAH_REQUIRE_PG=1 cargo test --locked -p toolaah-core-bin --test wire_wa_flow --test wa_intent_codec` ran against the scratch `toolaah-postgres`, which has the `vps` sync standby that `Db::tx` needs. The URL was masked and the superuser was used, because `full_db` applies every `contracts/sql` file. Result: 7 passed and 12 passed, `SKIP db lines: 0`. `cr175_wired_ai_fallback_applies_the_answer` and `cr175_wired_without_ai_url_is_chat` are among the 12.
- **Replay.** `cargo test -p toolaah-e2e replay -- --include-ignored --test-threads=1`: 24 passed and 5 failed (`replay e2e exit: 101`). The failures are listed under Regression check below.
- **Logs and teardown.** The core, bridge, ai-adapter and stub logs were captured before `docker compose -p toolaah-cr175 ... down -v`. `git checkout -- compose.test.yml` then ran from the trap, and `git status --porcelain -- compose.test.yml` printed nothing.
- **First run.** `run-54e361c0.log` is an earlier full run at `54e361c0`, before the extract log line was added. It gave the same replay results. Its wired tests failed only because they connected as `toolaah_app`, which cannot apply the SQL files.

## Cloud-path cases (the 7 the issue names)
`eyes` is the 👀 the harness counts at the stub. A failure line from `at_nfr_4_a` names every field that missed its `expect`, so a field it does not name was met.

| Case | `expect` | Result | Mismatch (from `at_nfr_4_a`) | Path in this run |
|---|---|---|---|---|
| GC-01a | writes 1, asks 0, eyes true | FAIL | writes 0; one text reply | The code parser reads `trade` with party "Chintamani next week", and `PetiDeal` refuses it (422 note). No AI call. |
| GC-01b | writes 1, asks 0, eyes true | **PASS** | none | Code `Unknown`, then AI (`mock:Ok`) booking, then 👀 and the trade with 👍 (claim DONE 200) |
| GC-01e | writes 0, asks 1, eyes true, MCX/net reply | FAIL | asks 0; eyes false; no MCX/net reply | Code `Ambiguous`, so chat (no AI by design). The ask is CR-176's. |
| GC-01i | writes 1, asks 0, eyes true | FAIL (eyes met) | writes 0; one text reply | AI (`mock:Ok`) booking in grams, then 👀. `PetiDeal` refuses a non-peti qty (422 note). |
| GC-03a | writes 1, asks 1, eyes true | FAIL | writes 0; asks 0 | The code parser reads `trade` with party "price Chintamani", and `PetiDeal` refuses it (422 note) |
| GC-03b | writes 1, asks 0, eyes true, no reply | FAIL | one text reply | M1 is a code booking (trade, 👍). M2 "Mcx price 159320" is code `fix`, and `PetiDeal` refuses `fix` (422 note). |
| GC-04a | writes 2, asks 0, eyes true | **PASS** | none | Both bodies: code `Unknown`, then AI (`mock:Ok`) booking, then 👀 and the trade with 👍 |

So GC-01b and GC-04a meet their `expect`, and eyes is true for GC-01b, GC-01i and GC-04a. The rest are rows in `defects.md`.

Supporting output in `run.log`:
- Per-message table (the full-corpus runs, 6 each):
  - GC-01b: 6 trades and 12 `wa_react` (👀 plus 👍);
  - GC-04a, each message: 6 trades and 12 `wa_react`;
  - GC-01i: 0 trades, 6 `wa_react` (👀) and 6 notes.
- Reactions by emoji on replay messages: 👀 28 and 👍 84.
- Adapter hits, from the core log (`toolaah-core.log`; the ai-adapter itself logs nothing, and `toolaah-ai-adapter.log` is empty). `AiClient` logs one line per extract.
  - There are 53 lines: 52 `ok provider=mock attempts=[mock:Ok]` and 1 `err AI_EXHAUSTED`.
  - The `AI_EXHAUSTED` line is `replay_missing_ai_fixture_key_fails_closed`, where the mock fails closed.
  - Mapped to cases by `N<k>`: GC-01b 7x, GC-01i 6x, GC-04a msg 1 6x and msg 2 6x, plus GC-01f (a limit order, so chat) and both GC-01g bodies (`other`, so chat), each closed 200 with no write, as expected.
  - One partial run reached 3 AI messages and passes the mapping filter. Its ids number from a different start, which explains GC-01b's 7th hit and the 1x rows under GC-01c and GC-01d. Those two cases are code-path deals: the per-message table shows their trades with one 👍 each and no 👀.

## Regression check
- GC-01c, GC-01d, GC-01f, GC-01g and GC-02a (green in `evidence/CR-170/run-0b4d531e.log`) are not in the `at_nfr_4_a` failure list, so they still meet their `expect`.
- `replay_zero_write_cases_write_nothing`: ok. `replay_corpus_twice_same_result`: ok. `full_golden_set_replays_within_5_min_on_fake_clock`: ok.
- Failing tests:
  - `at_nfr_4_a`: 11 cases. The 5 cloud cases above, plus GC-01h, 02b, 02c, 02d, 02e and 04b, which are code-path or M20/top-up cases failing as in CR-170.
  - `golden_wa_set_wired_replay_harness_p_smoke` and `replay_duplicate_webhook_is_idempotent`: both stop on GC-01a.
  - `replay_records_t0_to_t7_per_message`: GC-01e has no reply.
  - All of these failed in CR-170 for the same cases.
- **New failure: `at_nfr_1_a`.** NFR-1 reply p95 was 9692 ms, over the 8000 ms limit; the first run gave 9742 ms. In CR-170 it passed. AI-path messages now produce a send (👍 or a note), and the harness adds the fake time it advanced to the reply latency. The mock's 800 ms `delay_ms` runs on the ai-adapter's real `SystemClock`, while the harness advances the core and bridge fake clocks by 250 ms on every 20 ms poll. So 800 ms of real waiting is counted as roughly 10 s. See `defects.md` row 9.

## Files
- `run.sh`: the script.
- `run.log`: this run.
- `run-54e361c0.log`: the first run.
- `toolaah-core.log`, `toolaah-wa-bridge.log`, `toolaah-ai-adapter.log` (empty) and `toolaah-gowa-stub.log`: the service logs.
- `defects.md`: the defects.
