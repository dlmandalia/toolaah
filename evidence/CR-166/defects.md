# CR-166 defects (live U3.22 `notes`, run.log; core-bin tests, linux.log)

Run: `bash evidence/CR-166/run.sh` (scratch project `toolaah-cr166`, 55432 not published,
`default_issuer` inserted into the scratch DB only, core, bridge and ai-adapter restarted with
`--no-deps`, under `flock /home/dipen/.toolaah-factory/live-u322.lock`). Checkout 0147202a, base
origin/main a3a093ff (after #881, CR-167). The notes e2e passes 10 of 10 in one full run.

## What the live run shows

- Every outbox row (13: 9 ask questions, 4 LKS Delivery posts) is `DONE`, and each has exactly one
  id in `payload.gowa_msg_ids`: the bridge acked each post-only row once, with the GOWA id it sent.
- Asks 1, 4, 6 and 7 are `ANSWERED` by Y's reply to the question's recorded GOWA message id
  (`tests/e2e/notes/api.rs` `Ctx::answer` quotes the stub's `message_id`). The other asks stay
  `OPEN`, as their ATs expect.
- The bridge log has no `no claim_key or reply_to` line and no `outbox_errors` line. Its one
  `outbox_poll_failed` line is the poll that was running while core restarted after the
  `default_issuer` insert.

## Rows

| # | What | Where | Evidence |
|---|------|-------|----------|
| 1 | CR-165 row 1: fixed. A group reply is now matched to its ask exactly. | Bridge `handleGeneric` acks a post-only row with the sent `gowa_msg_id`. Core `WaOutbox::ack` records it in `outbox.payload.gowa_msg_ids` (`PgSentIds`) before `complete_kinds`. `wire/wa_flow.rs` `ASK_FOR_REPLY` returns only the OPEN `settle_prem` ask whose question row holds the replied-to id. The newest-OPEN fallback is gone. | `wire_wa_flow::cr166_reply_settles_only_the_ask_whose_question_it_quotes`: with two OPEN asks, a reply to `gowa-q-unrelated` settles nothing and a reply to `gowa-q-old` settles the older ask. `cr166_reply_before_its_question_ack_still_settles` checks the bounded re-check. run.log: the outbox rows show `gowa_msg_ids`, and 4 asks are `ANSWERED`. |
| 2 | CR-165 row 3: fixed, and delivery is now at least once. A post-only row stays `CLAIMED` until the bridge acks it and is handed out again after the lease. A failed GOWA send is not acked, so it is retried. | `bridge.rs` `WaOutbox::poll` no longer completes on hand-out. A lost ack after a good send can post a row twice. That is the trade-off the issue asks for. | `bridge_seams_post_only_row_claimed_until_ack_records_sent_id` and `bridge::tests` (MemStore, past `CLAIM_LEASE`). `bridge_seams_pg_kinds_and_ack` on Postgres. `cr165_wa_cut_then_answer_settles_and_posts_to_delivery`: the Delivery row is `CLAIMED` after it is handed out and `DONE` after its ack. run.log: one id per row, so nothing was sent twice. |
| 3 | Open, for a human: the shared `toolaah-test` stack was removed. The `evidence/CR-165/run.sh` template installs its `trap cleanup EXIT` before it renames the compose project. Its `down -v` uses `docker compose -f compose.test.yml` with no `-p`. A run stopped before the `sed` edit therefore runs `down -v` on the **shared** `toolaah-test` project. | My first CR-166 live run was stopped during the image build so it could be restarted on a newer commit. Its trap then ran `down -v` on `toolaah-test`. That removed `toolaah-test-toolaah-postgres-1`, `toolaah-test-toolaah-postgres-standby-1`, the `toolaah-test_pgdata_t` and `toolaah-test_pgdata_t_standby` volumes, and the `toolaah-test_default` network. It was not restored: I don't know which checkout or secrets started it. `evidence/CR-166/run.sh` and `tests.sh` now pass `-p toolaah-cr166` / `-p toolaah-cr166db` on every compose call, so their trap can only reach their own project. `evidence/CR-165/run.sh` and `evidence/CR-163/run.sh` still have the flaw and are not owned. | The aborted run's log was overwritten by the successful run. Its trap printed `Container toolaah-test-toolaah-postgres-1 Removed`, `Volume toolaah-test_pgdata_t Removed`, `Volume toolaah-test_pgdata_t_standby Removed` and `Network toolaah-test_default Removed`. To restore, bring up `toolaah-test` from the checkout whose `tests/.secrets` its users expect: `docker compose -f compose.test.yml --profile db up -d --wait`. |
| 4 | Open, environment. The factory test database in `~/.config/toolaah/test-pg-url` (`toolaah-rsc-pg`, 127.0.0.1:55433) has no streaming sync standby `vps`. `Db::tx` checks quorum before BEGIN, so every `wire_wa_flow` case fails there: claims stay `IN_PROGRESS`. This also happens on the base commit. | `crates/toolaah-db/src/db/quorum.rs`. `bridge_seams` passes there (20 of 20) because the outbox store does not use `Db::tx`. | On 55433: `wire_wa_flow_booking_stores_peti_count` fails with `claim not DONE: Some(("IN_PROGRESS", None))`, both on this branch and with origin/main's `bridge.rs`/`wa_flow.rs`. `evidence/CR-166/tests.sh` therefore runs both pg suites on a scratch `db`-profile project (`toolaah-cr166db`: primary plus a `vps` standby, `vps|streaming|sync`), reached on the container IP: linux.log has 20 of 20 and 10 of 10. |
| 5 | CR-165 row 5 (the sc16 Delivery post in flight when sc17 resets the stub) did not show up. | #881 (CR-167) made the notes suite drain the stub before the reset. | run.log: `notes::sc17::at_fr_128_a ... ok` in the full run, 10 of 10. |

No `tests/e2e/**` test looked wrong in this run.
