# CR-067 defects: receipts on Postgres and the lazy StockService

Base: origin/main 01e9f5b. Issue #612, ruling-0720 (Lakshmana for Dipen, 06-12 07:45 IST).

## Closed

| # | Was (evidence/U2.00c/defects.md) | Now | Pinned by |
|---|---|---|---|
| D-1 | `PgReceiptStore::context` returned INTERNAL: no source for a pending receipt's trade, lot, first seq or declared weights. | `POST /v1/receipts` names the buy trade (`trade_id`) and each bar carries `declared_weight`. `context(ctx, trade_id)` reads the trade on the reads pool (no write) and returns its `commodity_id` and `first_seq = 1`. Unknown id is `NOT_FOUND` 1003; a sell or void trade is `VALIDATION` 1001 on `trade_id`. | `pg::context_reads_buy_trade_d1` (rewritten in place of `pg::context_is_internal_d1`), `pg::context_unknown_trade_is_1003`, `pg::context_sell_or_void_trade_is_validation` |
| D-2 | `PgReceiptStore::save` returned INTERNAL: no source for the NOT NULL `bar.brand` and `bar.supplier_party_id`. | Each bar carries `brand`, stored byte for byte (never trimmed, folded or invented). `save` runs one `Db::tx()` in the lock order trade, receipt, bar: `select counterparty_id from trade where id = $1 and side = 'buy' and not void for share`, then the `receipt` insert (`received_at` from the Clock), then each `bar` with `supplier_party_id` = that `counterparty_id`. Any error drops the txn, so nothing is written. | `pg::save_writes_receipt_and_bars_d2` (rewritten in place of `pg::save_is_internal_d2`), `pg::save_unknown_or_sell_trade_writes_nothing`, `pg::save_takes_trade_for_share`, `pg::receipt_creates_rows_through_service`, `pg::receipt_duplicate_key_writes_nothing` |

`PgStockService::load` still reads the commodity map at build time. `LazyPgStockService::new` is
not async and runs no query; it builds `PgStockService` on the first `receipt`, `dup_bar` or
`patch_bar` call and retries a failed load on the next call. Pinned by
`pg::lazy_new_runs_no_query_unreachable`, `pg::lazy_load_failure_is_retried`,
`pg::lazy_delegates_dup_bar_and_patch_bar` and `pg::port_contract_arc_dyn_lazy_stock_service`.

## Lot rule (ruled, overturnable)

One lot per receipt, made by the server: `bar.lot = 'R' || receipt.id`, written as `R<receipt id>`
(for example `R17`), with the receipt's bars numbered `seq` 1..n in request order. No wire field
carries a lot or seq, and no sequence or table was added. This is the ruling-0720 answer (a) to
intake question 1; Dipen may overturn it. A change would touch only `PgReceiptStore::save` and
`PgReceiptStore::context` (`first_seq`).

## Choices to confirm

- A void buy trade is refused like a sell trade (`VALIDATION` on `trade_id`), with nothing written.
- `LazyPgStockService::tolerance` is sync, so before the first successful load it returns `BUSY`
  3004 and runs no query. No route calls `tolerance` directly today.
- `PgReceiptStore::save` re-reads `trade.commodity_id` under the `FOR SHARE` lock. If a trade patch
  changed it after the service checked the bars against the old commodity, the save returns
  `VERSION_STALE` 2001 and writes nothing (`pg::save_commodity_changed_writes_nothing`).
- A sell or void trade found only at save time (it changed after `context`) is `NOT_FOUND`, as the
  lock query finds no row.

## Still open

| # | Gap | Owner |
|---|---|---|
| D-3 | Still open. A duplicate key surfaces as INTERNAL: 23505 on `bar_dup_key_uq` (a receipt bar with the same supplier, `brand_norm` and `bar_no` as a live bar) or on `(lot, seq)`, and the sql/0209 `P0001` 2028 closed-short trigger, are mapped by `toolaah-db` before the store sees the SQLSTATE. The receipt is still all-or-nothing (`pg::receipt_duplicate_key_writes_nothing` checks both counts) but the code is untyped. | M01 (`toolaah-db`) + M00 error codes |
| UI | The Receipts screen (`toolaah-ui/src/screens/receipts/`) does not yet send `trade_id`, `brand` or `declared_weight`. The regenerated `toolaah-ui/src/api/gen/schema.d.ts` makes them required, so a type check of that screen's request body fails until the follow-up CR (`npm test` and `npm run build`, which `factory/checks.sh` runs, stay green; neither type-checks). | follow-up CR (Lakshmana) |
| wiring | `core-bin` still has to wire `LazyPgStockService` into the `StockService` slot. | U2.00q |
