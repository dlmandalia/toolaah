# U2.00c defects: contract gaps the M10 Postgres stores cannot close

U2.00c may edit only `crates/toolaah-stock/src/pg/**`, `crates/toolaah-stock/tests/pg/**` and
`evidence/U2.00c/**`. The gaps below need edits outside that set, or a product/contract decision.
Each one is logged here rather than guessed. Tests in `crates/toolaah-stock/tests/pg/main.rs` pin the
current behaviour.

| # | What | Why it cannot be built now | File or contract to change | Likely owner | Pinned by |
|---|---|---|---|---|---|
| D-1 | `PgReceiptStore::context` returns INTERNAL (detail names D-1) and touches no table. | `WriteCtx` holds only `source`, `actor` and `msg_id`; `POST /receipts` carries only `bars[{bar_no, weight}]` (`BarIn`). No table holds a pending receipt's trade, lot, first seq or per-bar declared weight (`receipt.packing_list_asset` is a blob). Looking up `trade.src_msg_id` from `msg_id` would be a guess. Until this is fixed, `POST /receipts` cannot succeed on Postgres. Same gap as U2.05 defect 7. | `contracts/openapi` `paths/stock.yaml` receipt body and `contracts/ports/src/dto.rs` `BarIn` (trade id, declared weight), or a new pending-receipt table in `contracts/sql/`; then `crates/toolaah-stock/src/receipt/store.rs` `ReceiptContext` source. | M00 contracts (product/contract decision, Lakshmana for Dipen), then U2.00z | `pg::context_is_internal_d1` |
| D-2 | `PgReceiptStore::save` returns INTERNAL (detail names D-2) and writes nothing. | `bar.brand` and `bar.supplier_party_id` are NOT NULL (sql/0007_bar_brand.sql), and neither `NewBar` nor `BarIn` carries them. `supplier_party_id` could come from `trade.counterparty_id`, but brand has no source, and inventing one would corrupt the FR-102 duplicate key (`bar_dup_key_uq`). Tied to D-1. | `crates/toolaah-stock/src/receipt/store.rs` `NewBar` (add `brand`, `supplier_party_id`), `contracts/ports/src/dto.rs` `BarIn` and `paths/stock.yaml` (add `brand`). | M00 contracts + M10 owner (product/contract decision) | `pg::save_is_internal_d2` |
| D-3 | 23505 on `bar_dup_key_uq` surfaces as INTERNAL, e.g. a `patch_bar` `bar_no` that collides with another live bar of the same supplier and brand. | `PgTx` (`crates/toolaah-db/src/db/tx.rs`) maps every sqlx error to a port `Error` before the store sees the SQLSTATE, and `crates/toolaah-db/src/db/error.rs` maps 23505 to INTERNAL. The sql/0007 comment gives this mapping to U1.19, which did not add it. U2.00c adds no error code and does not pre-check (spec "Out of scope"). | `crates/toolaah-db/src/db/error.rs` (or a SQLSTATE on the port `Error`) and `contracts/errors.toml` / `04-lld/00-error-codes.md` for the target code. | M01 (`toolaah-db`) + M00 error codes | none (out of scope) |

## Notes

- `patch_bar` trigger meanings are this unit's reading of CR-049, which names the codes but not
  their triggers: BAR_ALLOCATED = a live (non-`REVERSED`) allocation; WEIGHT_TOLERANCE = new weight
  differs from the stored weight by more than `commodity.weight_tolerance` (no declared weight is
  stored); an empty patch is VALIDATION 1001.
- `patch_bar` on a bar whose stored `bar_no` is null and whose patch has no `bar_no` returns
  VALIDATION `bar_no`/`required` (FR-51: every bar has a bar no.; `Bar.bar_no` is not optional, and
  the `Tx` port cannot bind a null).
