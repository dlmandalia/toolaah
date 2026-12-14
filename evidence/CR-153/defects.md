# CR-153 defects: what serving `GET /v1/events` from the event ledger leaves open

CR-153 adds `status_sse::EventsReader` / `EventStore` and `pg::PgEventStore` (one static, bound
SELECT on `event` in a READ ONLY REPEATABLE READ transaction), makes `StatusProvider` take the event
store next to the status store, and wires `PgEventStore` on the `PgDb` reads pool in
`crates/toolaah-core-bin/src/wire/read_metrics.rs`. `GET /v1/events` now answers 200 with ledger rows
instead of 500 / 9001 "events not served".

## `wire_read` result (AC5)

`cargo test -p toolaah-core-bin --test wire_read wire_read -- --exact --include-ignored` against the
compose.test.yml Postgres **fails only at `/v1/trades/{id+1000}/events`**, after every view of its
loop has passed, including `/v1/events` (`linux.log` and `windows.log`, wire_read section:
`/v1/events: 200 page, limit 201 422/1001`, then
`/v1/trades/1001/events: no complete response within 5 s, not a 404`). So `wire_read` keeps its
`#[ignore]`, whose reason now cites only row 1 below and this file. No assertion of `wire_read` was
changed or removed. Two lines were added: an `eprintln!` per passed view, so the run shows how far the
loop got, and a 5 s `tokio::time::timeout` around the unknown-trade GET, because the stream the
route opens never ends and the test otherwise hung (the first live run here never finished).

The new `wire_read_events` test carries this issue's acceptance on its own and passes (`linux.log`,
`windows.log`); `red.log` shows it failing with 500 / 9001 "events not served" before the fix.

| # | Gap | Evidence | Owner |
|---|---|---|---|
| 1 | **`/v1/trades/{id}/events` for an unknown trade is not 404 / 1003** (evidence/CR-142/defects.md row 2, still open). Core-bin's `TradeEvents::subscribe` ignores the id and opens a 200 `text/event-stream` for any trade, so `wire_read`'s last assertion cannot pass and the response never completes. | `linux.log` / `windows.log` wire_read section; `crates/toolaah-core-bin/src/wire/trades.rs` (`OpenTradeEvents`) | CR-115 owner (`wire/trades.rs`): check the trade exists before subscribing; then un-ignore `wire_read` |
| 2 | **Doc drift outside CR-153's owned paths.** (a) `crates/toolaah-read/src/views/mod.rs` line 7: "Over Postgres the provider is `status_sse::StatusProvider` with `pg::PgStatusStore` (CR-133)"; it now also takes `pg::PgEventStore` (CR-153). `views/read_views.rs` only says `status`/`events` are forwarded to the provider, which is still true, so it is not stale. (b) `crates/toolaah-core-bin/tests/wire_read_mount.rs` line 2 names `StatusProvider<PgStatusStore>`; the type is now `StatusProvider<PgStatusStore, PgEventStore>`. (c) `evidence/CR-142/defects.md` row 1 (`wire_read` fails on `/v1/events`, "events not served") and the matching `evidence/CR-133/defects.md` events row are closed by this change. | the cited lines | `views/**` owner (M26 / CR-133); `wire_read_mount.rs` owner (CR-142); `evidence/CR-133/**`, `evidence/CR-142/**` owner (merger) |
| 3 | **Stale ignore reasons on other `wire_read.rs` tests, left as they are.** `at_fr_33_a`, `at_fr_62_a` and `at_nfr_2_a` still say "Read impl missing (toolaah-read not a core-bin dependency ...)", and `wire_read_sse_smoke` "/v1/trades/{id}/events not mounted" (evidence/CR-142/defects.md row 4b). CR-153's spec scopes its `wire_read.rs` edits to `wire_read` and the new test, and keeps `wire_read_sse_smoke` ignored, so they are not touched. | `crates/toolaah-core-bin/tests/wire_read.rs` ignore attributes | U2.09 / CR-142 follow-up |

## Notes

- The `MockSettings::get("reminder.premium_min"): No matching expectation found` panic in the
  `wire_read` output is the scheduler worker on `db_app`'s mock `Settings`; the app restarts the
  worker, and it is not a `wire_read` assertion. `wire_read_events` runs on the same `db_app` and
  passes.
- `evidence/CR-133/defects.md` row 1 left the item shape and the `object_id` type rule open. CR-153
  takes them from `contracts/schemas/event.schema.json` (`object_id` a string, `at` a date-time,
  `before` / `after` object or null) and matches the port's `i64` as its decimal text
  (`i64::to_string`) against the `text` column, as its spec says.
- The query has no statement timeout, matching `PgStatusStore` (spec "Assumptions"). With no filter
  it pages the whole ledger by `seq` (primary key); with both filters it can use
  `event_object_ix (object_type, object_id, seq)` (sql/0015).
- `toolaah_ro` already has SELECT on every table in sql/0014, including `event`, so no grant change
  is needed for the reads pool.
