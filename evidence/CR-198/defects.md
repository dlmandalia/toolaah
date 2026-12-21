# CR-198 defects (outside the owned paths; for the merger)

## D1: `toolaah_app` cannot take `invoice_bind_prompt FOR SHARE`, so every confirm is `42501`

- **Where:** `contracts/sql/0208_invoice_query_guards.sql` line 250,
  `grant select, insert on invoice_adjust, invoice_bind_prompt, banner to toolaah_app`, against
  `crates/toolaah-docs/src/invoice/sql.rs` `BIND_PROMPT_SHARE`
  (`SELECT old_invoice_id, new_invoice_id FROM invoice_bind_prompt WHERE token = $1 FOR SHARE`),
  the txn.md §3 token check (R2-3: "`invoice_bind_prompt FOR SHARE`"). PostgreSQL requires UPDATE
  privilege (on at least one column) for any `FOR UPDATE` / `FOR NO KEY UPDATE` / `FOR SHARE` /
  `FOR KEY SHARE`, on top of SELECT. No later file in `contracts/sql` grants UPDATE on
  `invoice_bind_prompt` to the app.
- **Seen:** on PostgreSQL 16.16 with `contracts/sql` of origin/main `9ca3bdb5`, as `toolaah_app`:
  `42501 permission denied for table invoice_bind_prompt`, at the `BIND_PROMPT_SHARE` step, right
  after `INVOICE_LOCK_PAIR`, in every confirm (`linux.log`).
- **Effect:** the UI and WA confirm txns (`CONFIRM_UI_PLAN`, `CONFIRM_WA_PLAN`) can never reach the
  CAS as the app; `crates/toolaah-core-bin/src/wire/invoice.rs` binds the same constant, so the live
  confirm route fails the same way. No write happens (the txn rolls back), so no invariant breaks,
  but no supersede can commit.
- **Tests that stay red** (they keep asserting the LLD behaviour, requirement 11):
  - `invoice_g7_races::confirm_x100`: `rounds=100 overlapped=0 violations=100`; each round both
    txns fail at `BIND_PROMPT_SHARE` and the old row stays CURRENT with no adjust row.
  - `invoice_g7_races::lock_order_confirm_supersede`: the probe records `trade`, `invoice` (ids
    ascending) and then stops; `pg_locks.txt` holds the three snapshots taken before the failure.
  - `invoice_g7_bench::bench_invoice_txns`: `confirm` and `confirm_dn_adjust` have
    `errors = 200` and no timings, so the test and `ops/bench/invoice/run.sh` exit 101.
    `ingest` and `first_current` are measured (`bench.json`).
- **Checked:** with `grant update on invoice_bind_prompt to toolaah_app` added on the owner
  connection after the migrations (local run only, not committed, no numbers kept), all nine tests
  pass: `confirm_x100` 100 rounds, 100 overlapped, 0 violations (100 replays), and the confirm lock
  order is `(trade) (invoice, new) (invoice, old) (invoice_bind_prompt) (settlement) (note)
  (invoice_adjust) (outbox) (ledger_head)`, in `lock_order.txt` order. No other gap showed behind
  this one.
- **Fix (follow-up, contracts owner):** a new migration that grants `toolaah_app` the UPDATE the
  share lock needs on `invoice_bind_prompt`, with a guard so the token rows stay write-once (for
  example a column-level `grant update (at)` plus a `before update` trigger that rejects any
  change), or an LLD ruling that replaces the `FOR SHARE` token read. Then re-run
  `evidence/CR-198/run.sh`.
- **Ruling (2026-12-21):** accepted for CR-198 as documented gap evidence; the AC2/AC8 red
  results on confirm stay as recorded and no assertion is relaxed. The contracts fix and the full
  green re-run of `evidence/CR-198/run.sh` are tracked in #951 (CR-202, D-682).
