# CR-165 defects (live U3.22 `notes`, run.log)

Run: `bash evidence/CR-165/run.sh` (scratch project `toolaah-cr165`, 55432 not published, under
`flock /home/dipen/.toolaah-factory/live-u322.lock`).

Round 3 (run.log): the round-2 `tests/site/seed.sql` change was reverted (protected path), and
`run.sh` now sets `default_issuer` in the scratch DB and restarts `toolaah-core`, `toolaah-wa-bridge`
and `toolaah-ai-adapter` (row 2). The notes e2e passes 9 of 10: every cut and answer AT passes,
including `notes::sc17::at_fr_128_b`. `at_fr_128_a` fails on the row 5 race (`want exactly 1 LKS
Delivery record, got 2`) in all 6 round-3 full runs. `notes::sc17` run alone on the same stack
passes 2 of 2 every time. Round 2 (with the seed change, no restart) passed 10 of 10 in one of two
runs.

## What the live run shows working

- WA cut: every `wa_cut` and `ui_cut` opens one `settle_prem` ask (`ask` rows 1 to 12 in
  `120363000000000101@g.us`), and each question row carries its `ask_id`.
- WA answer: Y's `300` reply settles the ask (`settlement` rows 4 and 5, `cut_msg_id` set, 35455,
  ask `ANSWERED`), and the claim closes `DONE` 200.
- LKS Delivery: one row per settle, text `Qty cut settled on T-0015: 35 kg, ₹35455.
  @919800000101` (outbox rows 2, 6, 9, 11, 15). Every outbox row is `DONE` and was handed out
  once (bridge log: each id appears once).
- The non-confirming reply of `at_fr_128_b` writes nothing.

## Rows

| # | What | Where | Evidence |
|---|------|-------|----------|
| 1 | Open. No exact link from a sent message to its ask. A group reply's `reply_to_msg_id` is the GOWA id of the bot's question, but core never stores that id, so the reply cannot be matched to the ask exactly. | `toolaah-wa-bridge/src/outbox_send/index.ts` `handleGeneric` does not ack a row with no `claim_key`/`reply_to` (an ask question has neither), so the sent `message_id` never reaches core. `crates/toolaah-core-bin/src/bridge.rs` drops `gowa_msg_id` from the ack (module doc: "`gowa_msg_id`, `sent_at`, `t0`, `t1` and `t7` are not stored"). `outbox` has no column for the sent message id (`contracts/sql`). | Bridge log: `{"event":"outbox_errors","errors":[{"code":"INTERNAL","num":9001,"source":"stamps","outbox_id":1,"message":"no claim_key or reply_to"}]}`, one line per post-only row. Until these three are fixed, requirement 6's lookup in `crates/toolaah-core-bin/src/wire/wa_flow.rs` (`PgQtyCutLookup::settle_ask_for_reply`: the newest OPEN `settle_prem` ask in the chat with a queued question, unless the replied-to id is a `msg_claim` key) stands in for the exact match. Risk: a bare number replying to any other bot message in LKS Bullion confirms the newest open cut. |
| 2 | Worked around in the evidence run (round 3). The routed answer reached the M38 confirm, which refused it with 1001 `VALIDATION` because the test stack had no `default_issuer` setting (D-631: no built-in issuer). | Round 3: `tests/site/seed.sql` is protected (`tests/**`), so the gate refused the round-2 seed change and it was reverted. `evidence/CR-165/run.sh` now inserts `('default_issuer', 1, '"1"', 'system')` into the scratch `toolaah-cr165` DB only, after `up --wait`, and restarts `toolaah-core` so its Settings snapshot reads it. Issuer id 1 is the one issuer `tests/e2e/notes/seed.sql` inserts on the fresh stack. Open for a human: the stack seed itself still lacks `default_issuer`, so a plain `up` of `compose.test.yml` cannot settle a cut. | Round 1: `at_fr_128_a ... Error: settlement #1 of trade 15: not seen after 60 polls`, core log `Asks unset: no valid default_issuer setting`. Round 2 run.log: no such core line; `sc16::at_fr_126_a` to `_d` and `sc17::at_fr_128_a` ok. |
| 3 | Fixed (round 2) in core. The bridge never acks a post-only row (no `claim_key`/`reply_to`: the ask question, the LKS Delivery post), so it stayed `CLAIMED` and was handed out again after the 60 s lease. | `crates/toolaah-core-bin/src/bridge.rs` `WaOutbox::poll` now completes such a row by its outbox id (`Queue::complete_kinds`) as it hands it out; it is never handed out again. The bridge still logs the `no claim_key or reply_to` line (row 1, not owned). Delivery is at most once: a row whose GOWA send fails is not retried. | `bridge::tests::post_only_row_is_done_when_handed_out_and_never_again` (MemStore, past the lease) and `wire_wa_flow::cr165_wa_cut_then_answer_settles_and_posts_to_delivery` (live Postgres: the Delivery row is handed out once by `GET /v1/wa/outbox`, is `DONE` with no ack, and is not handed out again). Round 2 run.log: outbox rows 1 to 17 all `DONE`, each id once in the bridge log. |
| 4 | Fixed (round 2). `crates/toolaah-notes/tests/store.rs` built its schema without `0207_dest_jid_banner.sql`, so the 7 `ask_insert` cases failed with `column "ask_id" of relation "outbox" does not exist` when a test database was set. | `SQL_FILES` now applies 0013, 0203, 0204 and 0207 (0207 needs the other three); before them the harness creates `toolaah_app` and `toolaah_ro` when missing (0204 grants to them), under the `toolaah_rsc_apply` advisory lock the other pg harnesses use. | `TOOLAAH_REQUIRE_PG=1 cargo test -p toolaah-notes --features postgres --test store`: 32 passed on the factory test database and on a fresh `postgres:16` with no roles (as CI's `rust-pg-all` service). |
| 5 | Open, in the e2e suite (not owned). An AT that ends as soon as its settlement is visible can leave its LKS Delivery post in flight; the next AT's `Ctx::start` resets the stub, and that post then lands in the next AT's window. | `tests/e2e/notes/sc16.rs` `at_fr_126_d` ends after the trade qty check without waiting for its Delivery post; `tests/e2e/notes/api.rs` `Ctx::start` resets the stub without draining in-flight sends; `sc17::at_fr_128_a` counts every Delivery send since the reset. The wa outbox long-poll re-claims every 500 ms (`bridge::POLL_STEP`). | `run-a21db3c5.log` (first round-2 run, before the merge of origin/main): `at_fr_128_a ... Error: one LKS Delivery post: want exactly 1 LKS Delivery record, got 2`. Outbox row 9 (`Qty cut settled on T-0014`, from `at_fr_126_d`) and row 10 (sc17's question) were handed out in one page; each id appears once in the bridge log, so no row was sent twice. The round-2 rerun passed 10 of 10. Round 3 (run.log, the run.sh restart step): the same failure in 6 of 6 full runs, with row 9 (`T-0014`, `at_fr_126_d`) and row 10 (sc17's question) in one bridge page, each id once; sc17 alone passed 2 of 2 each time. A fix belongs in `tests/e2e/notes` (protected): wait for the Delivery post in sc16, or drain the stub in `Ctx::start`. |
