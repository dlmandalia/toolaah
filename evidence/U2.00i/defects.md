# U2.00i defects: what the M18 Postgres side does not cover

U2.00i adds `toolaah_delivery::pg::{PgHandoverStore, PgDelivery}` behind the `postgres` feature.
`PgDelivery` closes `evidence/U2.06/defects.md` row 1 for `DeliveryService`: a type in `src/` now
implements the port. The gaps below are left open because fixing them needs a path this unit does
not own (spec Out of scope; issue #506 "anything else needed = `defects.md` entry, not an edit").

| # | Gap | What is missing | Owner | What unblocks it |
|---|---|---|---|---|
| 1 | No Postgres `ExtraShortStore` | The frozen schema has nowhere for: an extra bill or invoice line, the invoice extra-weight rate, the delivery-day rate, the rate basis, the "settled" flag, and a single `trade` rate column for `TradeRow.rate` (sql/0003 `trade` has `premium_paise`, `mcx_paise`, `gst_incl_price_paise` and spot inputs, not one rate). `04-lld/10-delta-v053-txn.md` §4 refers to `invoice_line` and migration 0212, which are not in the tree. `PgDelivery` is generic over a caller-supplied `ExtraShortStore`; until a real one exists, U2.00z keeps `extra_short` on its stand-in. | M18 / U2.00z integrator, with the schema owner | A migration that adds the extra bill / invoice line, both rates, the rate basis, the settled flag and a single trade rate (the 0212 named in 10-delta-v053-txn §4), then a `PgExtraShortStore` on it |
| 2 | No Postgres `FenceStore` | `Tx` has only `execute` (row count) and `fetch_i64` (column 0 of the first row). `ALLOC_LOCK_RECHECK_SQL` returns 5 columns over many rows, so `lock_allocations_recheck` cannot be implemented through the port, and a trait impl needs both methods. | `contracts/ports` owner (CR) | A ports CR that adds a row-returning `Tx` method (for example `fetch_rows` returning several `i64`/text columns), then a `FenceStore` impl in `src/pg/` |
| 3 | `cut_fence` is not on the handover path | `Handover::handover` locks and plans in one transaction with no earlier read, so there is no `FenceExpect` to recheck against. `PgHandoverStore::lock` takes `trade FOR SHARE` then `allocation FOR UPDATE` (the F8 order), but the full F8 version recheck (`trade.version`, `delivered_peti`) is not done. | M18 owner (`src/handover/flow.rs`) | A change to `handover/flow.rs` that carries a pre-transaction read into the transaction and calls `cut_fence` (needs row 2 first) |
| 4 | `2028 TRADE_CLOSED_SHORT` surfaces as `INTERNAL` | The 0209 trigger `trg_allocation_closed_short_2028` raises `'2028 TRADE_CLOSED_SHORT ...'` with SQLSTATE P0001. `ErrorCode` has no `TradeClosedShort` variant, and `toolaah-db` `db/error.rs` maps every SQLSTATE except 40P01/40001/55P03 to `INTERNAL`. Test `release_on_closed_short_trade_is_internal` asserts today's `INTERNAL` and the `2028 TRADE_CLOSED_SHORT` text in `detail`. | `contracts/errors.toml` / `contracts/ports` error owner, and `toolaah-db` (M01) | A new error code for 2028 in `errors.toml` and `ErrorCode`, and a P0001 + message-prefix mapping in `toolaah-db`; then change the test's expected code |
| 5 | Stale module docs | `crates/toolaah-delivery/src/handover/mod.rs` ("Its SQL implementation lives in U2.06"), `src/handover/store.rs` ("U2.06 implements it in SQL") and `src/extra_short/mod.rs` ("U2.06 implements it in SQL", twice) are now wrong: U2.06 wired core-bin, and the SQL `HandoverStore` is U2.00i's `src/pg/`. Not in this unit's owned paths. | M18 owner | A doc-only edit of those three files pointing at `src/pg/` (handover) and at row 1 (extra/short) |

## Notes

- With `--features postgres`, cargo prints `warning: unused dependency 'sqlx'` for
  `crates/toolaah-delivery/Cargo.toml`. That is expected: `src/pg/` runs everything through the `Tx`
  port and must not call `sqlx` (spec Requirement 3), so only `tests/pg/` uses it, for the test `Tx`.
  It is a cargo manifest warning, not a rustc or clippy warning, so `-D warnings` still passes. The
  manifest belongs to U2.00p, so it is not changed here.
