# CR-165 defects (live U3.22 `notes`, run.log)

Run: `bash evidence/CR-165/run.sh` (scratch project `toolaah-cr165`, 55432 not published, under
`flock /home/dipen/.toolaah-factory/live-u322.lock`). `notes::sc17::at_fr_128_b` passes.
`notes::sc17::at_fr_128_a` still fails, at the M38 confirm (row 2), so the Delivery post is not
checked live.

## What the live run shows working

- WA cut: every `wa_cut` and `ui_cut` opens one `settle_prem` ask (`ask` rows 1 to 8, all
  `OPEN` in `120363000000000101@g.us`), and each question row carries its `ask_id` (`outbox` rows
  1, 3, 4, 5, 7, 9, 11, 12). The stub got the question (`## stub sends`: `Q-008 Cut on T-0017:
  35 kg, sq-off MCX 152439. ...`). The suite's `ask_in(.., None)` passed for sc17: the first error
  moved from `settle_prem ask None posted in 120363000000000101@g.us: not seen after 60 polls` to
  the settlement step after it.
- WA answer: Y's `300` reply is routed to the M38 confirm (it comes back as a 1001 note, row 2).
  The non-confirming reply of `at_fr_128_b` writes nothing.

## Rows

| # | What | Where (not owned) | Evidence |
|---|------|-------------------|----------|
| 1 | No exact link from a sent message to its ask. A group reply's `reply_to_msg_id` is the GOWA id of the bot's question, but core never stores that id, so the reply cannot be matched to the ask exactly. | `toolaah-wa-bridge/src/outbox_send/index.ts` `handleGeneric` does not ack a row with no `claim_key`/`reply_to` (an ask question has neither), so the sent `message_id` never reaches core. `crates/toolaah-core-bin/src/bridge.rs` drops `gowa_msg_id` from the ack (module doc: "`gowa_msg_id`, `sent_at`, `t0`, `t1` and `t7` are not stored"). `outbox` has no column for the sent message id (`contracts/sql`). | Bridge log: `{"event":"outbox_errors","errors":[{"code":"INTERNAL","num":9001,"source":"stamps","outbox_id":1,"message":"no claim_key or reply_to"}]}` (ids 1, 3, 4, 5, 7, 9, 11, 12; id 1 again after the lease). The question rows stay `CLAIMED`. Until these three are fixed, requirement 6's lookup in `crates/toolaah-core-bin/src/wire/wa_flow.rs` (`PgQtyCutLookup::settle_ask_for_reply`: the newest OPEN `settle_prem` ask in the chat with a queued question, unless the replied-to id is a `msg_claim` key) stands in for the exact match. Risk: a bare number replying to any other bot message in LKS Bullion confirms the newest open cut. |
| 2 | `at_fr_128_a` (and `sc16::at_fr_126_a`, `_c`, `_d`): the routed answer reaches the M38 confirm, which refuses it with 1001 `VALIDATION` because the test stack has no `default_issuer` setting, so the DN/CN note has no issuer. No settlement is written and the claim closes 422 with the group note. | `tests/site/seed.sql` seeds `fr60_bullion_jid`, `fr60_delivery_jid` and one `issuer` row, but no `default_issuer` setting (protected `tests/**`). The rule is `crates/toolaah-notes/src/note.rs` D-631: "the invoice issuer of the settled booking, else Settings `default_issuer`; with neither ... 1001 `VALIDATION`. There is no built-in issuer." | run.log: `test notes::sc17::at_fr_128_a ... Error: settlement #1 of trade 15: not seen after 60 polls`; `msg_claim` rows `U32226F49C6417`, `U32268DCEA4E67`, `U322A22BD57080`, `U322B0EB088235` `DONE` 422; outbox rows 2, 6, 8, 10 `wa_reply DONE ... Some details are missing or wrong. Please check and send again.`; `settlement` 0 rows; core log `toolaah-core-bin: Asks unset: no valid default_issuer setting`. Reproduced in `crates/toolaah-core-bin/tests/wire_wa_flow.rs`: with `default_issuer` left out of the settings, Y's `300` closes 422 with one note; with it, the same reply settles (35455) and posts the Delivery text. |
| 3 | Not reached live (blocked by row 2), expected to fail next: the LKS Delivery row has no `claim_key`/`reply_to` either, so the bridge sends it and never acks it (row 1's `handleGeneric`). After the lease it is handed out again, which can make a second Delivery send where `at_fr_128_a` wants exactly 1. | `toolaah-wa-bridge/src/outbox_send/index.ts` `handleGeneric`. | Same bridge log pattern as row 1 for every row without stamps; row 1 was handed out and refused twice in this run. |
| 4 | `crates/toolaah-notes/tests/store.rs` builds its schema from 10 SQL files that stop before `0207_dest_jid_banner.sql`, so its schema has no `outbox.ask_id`. With a test database, the 7 cases that call `ask_insert` now fail with `column "ask_id" of relation "outbox" does not exist`. Without `TOOLAAH_TEST_DB_URL` (as in `factory/checks.sh`'s workspace run) they skip. | `crates/toolaah-notes/tests/store.rs` `SQL_FILES` (not owned). | With `ALTER TABLE outbox ADD COLUMN ask_id bigint` added after the migrations (a local probe, not committed), all 32 cases pass, including `head_write_inserts_events_moves_head_and_queues_the_post` and `settle_confirm_in_on_pg_stores`. |
