# CR-115 defects: decisions and follow-ups for the merger (2026-12-10)

CR-115 (#739, as rescoped at intake) adds `PgTrade::get` (the read side of `toolaah-trade`), the api
seams `trade_reader` (`PgTradeReader`) and `trade_events` (`OpenTradeEvents`) in core-bin
`wire/trades.rs`, set with a `PgDb` next to `TradeService`, and two non-`PORTS` slots for them in
`state.rs` that `app::api_state` passes to the api. `/v1/trades*` are now mounted and the
`STILL_3004` pin lists are empty. `run.sh` makes the evidence: Linux in `linux.log`, Windows in
`windows.log` (no Windows-native cargo on this host, so the same script runs in WSL2 launched from
the Windows host, as CR-105). Both run on the compose.test.yml db profile (127.0.0.1:55432, primary
with its standby) under nextest, one process per test.

## D1: pin-file edits (the 3004 sweep)

The `/trades*` pins lived in two files; both are edited in this CR:
- `crates/toolaah-core-bin/tests/pg_boot.rs`: the seven `/trades*` entries leave `STILL_3004` (now
  empty; the `got == want` assertion stays); `/trades`, `/trades/1`, `/trades/1/fix`,
  `/trades/1/cancel`, `/trades/1/side-fix` and `/trades/1/premium` join `LIVE`;
  `/trades/1/events` is checked apart from the sweep (`first_frame`: `200`, `text/event-stream`,
  first frame `retry: 2000`), because `common::get` reads to EOF and the stream does not end.
- `crates/toolaah-core-bin/tests/e2e/main.rs`: the same three changes, plus the step comment and
  header that said trades answer 3004. The trades stay seeded by SQL.

## D2: the event stream is open-only (no replay source, no not-found check)

`TradeEvents::subscribe` must return events with `seq > after_seq` and then live ones, and
`NOT_FOUND` for an unknown trade (`crates/toolaah-api/src/routes/trades.rs`). Neither is met:
- **No replay source.** No stored per-trade re-allot event with a seq exists: `event` is the hash
  ledger and outbox `reallot` rows are jobs. Nothing pushes live re-allot events to the stream
  either (the core-bin `SseHub` has no event id or replay, evidence/U2.09/defects.md row 4). So
  `OpenTradeEvents` sends no event; the client gets `retry: 2000` and a `: ping` every 15 s. It never
  invents one.
- **No not-found check.** `subscribe` is synchronous and a blocking DB call in it is out of scope,
  so an unknown trade id also gets `200` and the open stream (asserted in
  `wire_trades_events_end_on_shutdown`), not 404 / 1003. `GET /v1/trades/{id}` does answer 404 /
  1003 for an unknown id.
- **Lifetime.** The sender is held by one task with no DB connection until the client goes or app
  shutdown starts; then the body ends, so an open stream never holds up the HTTP drain. The
  shutdown signal reaches the wire file through `StateBuilder::shutdown()` (the channel is now made
  in `StateBuilder::new` instead of `build`; same one signal).

**API-behaviour call: a human may want to confirm the open-only stream.** Owner of the replay /
live push: follow-up CR (not filed), together with the U2.09 SSE event id / replay row.

## D3: `reallot_state` is always `Done` on a read

The `trade` table has no re-allot column, so `PgTrade::get` returns `Done`, as `Writer::read`
already does; writes return `Pending`. A real source (for example `PENDING` while an outbox
`reallot` row is open) is out of scope.

## D4: two `wire_trades.rs` tests stay ignored

- `at_fr_7_a` posts a trade with no `counterparty_id`, which `TradeCreate.required`
  (`core-v1.yaml`) and the route's `CREATE_REQUIRED` refuse (and `trade.counterparty_id` is
  `not null`); it then reads `/v1/pending`, which these tests serve from the `Read` mock. Needs a
  contract decision and the real `Read`.
- `at_fr_105_a` sends `legal_entity_id` on `TradeCreate`, which is not a contract field, so the
  route refuses it as an unknown key. Needs an openapi and port change.

Neither was rewritten into a weaker test. Owner: contract CR (not filed).

## Test-file edits for human-land (`crates/*/tests/`)

- `crates/toolaah-core-bin/tests/pg_boot.rs`, `crates/toolaah-core-bin/tests/e2e/main.rs`: D1.
- `crates/toolaah-core-bin/tests/wire_trades.rs`: `wire_trades`, `at_fr_10_a` and
  `wire_trades_parties_smoke` move from `FakeConnector`/`MockDb` to `trades_app`
  (`common::full_db` + `common::pg_app`, `SeqLedger`, legal entities 1 and 2 seeded) and lose
  `#[ignore]`; they print `SKIP db` without a test database. Fixture fix only: `trade_type`
  `"standard"` -> `"NORMAL"` (the create rules accept `NORMAL` / `INCOMPLETE`), and in `wire_trades`
  the trade it fixes is created by `unfixed_body` (`UNFIXED_MCX_LATER`, no `mcx_paise`), because
  `POST /fix` takes only that pricing type (FR-101; any other is 422 `not_unfixed_mcx_later`,
  `crates/toolaah-trade/src/fix_cancel/mod.rs`). No assertion is removed or weakened; each test now also awaits `app.done` and drops its schema.
  `wire_trades_parties_smoke` also asserts `trade_reader` / `trade_events` set,
  `wire_trades_sets_merged_impls` asserts both unset without a `PgDb`. New
  `wire_trades_events_end_on_shutdown` (requirement 9c). `at_fr_7_a` / `at_fr_105_a`: new ignore
  reasons only (D4).
- `crates/toolaah-core-bin/tests/pg_slots.rs`: `trade_reader` and `trade_events` asserted set.
- `crates/toolaah-trade/tests/pg/main.rs`: new `pg_get_returns_current_version_and_not_found`.
