# CR-122 (D-602b): real M38 Postgres slots

Issue #779. Run logs: `linux.log` (`bash evidence/CR-122/run.sh linux`) and `windows.log` (the same
script launched from the Windows host into WSL2), against the compose.test.yml `db` profile (127.0.0.1:55432, primary with its streaming sync standby `vps`).

## What is live

With `Deps.pg` present, `wire::notes::wire` sets:

- `NoteService` = `Notes<PgNoteStore>`;
- `SettleService` = `Settle<PgSettleStore, PgNoteStore, TradeCutter<PgCutStore>, ledger_event_hash>`.

Every store is on the `PgDb` reads pool. The writes go through the caller's `Tx` from `Deps.db`.
Without a `PgDb` both slots stay unset, as before.

## Pool-read invariant (`PgCutStore`)

The `Tx` port returns only a row count or one `bigint`, and it binds no array. So `PgCutStore`:

1. locks the trade's `allocation` rows `FOR UPDATE` in id order in the caller's `Tx`, with
   `LOCK_ALLOCATIONS_SQL` through `Tx::execute`. The caller already holds `trade FOR UPDATE`.
   0 rows means no trade: `NOT_FOUND`.
2. reads the `CutSnapshot` through its pool with `SNAPSHOT_ALLOCATIONS_SQL`, the read-only twin.
3. reverses with `REVERSE_ALLOCATIONS_TEXT_SQL`, the ids bound as one comma-separated text value
   cast to `bigint[]` (at most 32 ids).

The snapshot is read after the locks and before this txn writes `trade` or `allocation`, so under
READ COMMITTED the committed rows are the rows under the locks. This is the convention
`PgNoteStore` / `PgSettleStore` already use. `pg_cut_store_partial_reversal_newest_first` shows the
rows are held: a `FOR UPDATE NOWAIT` from another connection gets `55P03` until COMMIT.

## The hash rule `H` changed signature

`Settle`'s `H` bound is now `Fn(&Hash32, EventSeq, &NewEvent) -> Result<Hash32, Error>`, and
`chain` propagates the error with `?`. The wired rule is `toolaah_notes::store::ledger_event_hash`,
which only calls `toolaah_ledger::append::event_hash_v1(prev, seq, None, event, &Bump::new())`.
`event_hash_v1` can fail (an unknown future `Source` / `ParseMethod`), and turning that into a
hash would corrupt the chain. Any caller that builds `Settle` with an infallible hash fn must
now return `Ok(..)`. `settle_chain_matches_ledger_event_hash_v1` checks that every stored `event.hash`
equals `event_hash_v1` for the recorded event, that `prev_hash` chains, and that `ledger_head`
holds the last seq and hash.

## The settle jids need a restart

`SettleConfig.bullion_jid` and `delivery_jid` come from the Settings `fr60_bullion_jid` and
`fr60_delivery_jid`. They are read once, when `wire` runs, so a changed value takes effect only
after a restart. Each value must be a JSON string that is not empty after trim. When either is
missing, empty or not a JSON string, `SettleService` stays unset: the routes answer 503 / 3004 and
prod exits 4. No placeholder jid is used. `NoteService` is still set.

## U2.28 defects closed

This CR closes `evidence/U2.28/defects.md` (b), (c) and (d):

- core-bin enables `toolaah-notes/postgres`;
- a Postgres M09 `CutStore` exists (`toolaah_trade::pg::PgCutStore`);
- `wire::notes::wire` sets both M38 slots.

`notes_pg_qty_cut_confirm_settlement_and_note_through_the_router` runs qty-cut (HTTP 202) ->
confirm (wired `SettleService`) -> `GET /v1/settlements` / `GET /v1/notes` through `app::router`.
It then checks the rows: settlement, ISSUED note and `note_number`, `trade.qty` lowered at
version + 1, the newest allocation REVERSED, two new events chained to `ledger_head`, the
`wa_reply` outbox row, and the ask ANSWERED.

## Environment notes

- `PgDb::tx` runs the quorum pre-check, so the `PgCutStore` tests and the router flow need the
  sync standby `vps`. On a single Postgres they fail with `QUORUM_LOST`, like the toolaah-db
  suites (evidence/CR-117/defects.md D5). `factory/checks.sh` does not export
  `TOOLAAH_TEST_DB_URL`, so the gate runs them as `SKIP`.
- The confirm has no HTTP or WA route yet (out of scope). The test confirms through the wired
  slot and seeds the answer's `msg_claim` by SQL.
