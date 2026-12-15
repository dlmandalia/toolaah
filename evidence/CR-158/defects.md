# CR-158 defects: what the peti ApplyDeal and WaFlow wiring leave open

Each gap is in a file CR-158 does not own, or is a v1 limit the spec records. None is worked
around and no test is weakened.

| # | Gap | File (not owned) | Evidence | Owner |
|---|---|---|---|---|
| 1 | **The peti count is not stored.** A WA booking writes `trade.qty_packages` NULL. `TradeCreate` has no package-count field and `create_in_tx` binds NULL for the column, so `PetiDeal` cannot pass it; a follow-up UPDATE would make the `trade.create` event's after-image disagree with the REST path. | `contracts/ports/src/dto.rs` (`TradeCreate`), `crates/toolaah-trade/src/create/in_tx.rs:55-59` | `$ grep -n "qty_packages\|NULL" crates/toolaah-trade/src/create/in_tx.rs` → `55:     commodity_id, qty, qty_packages, ...` / `59:     VALUES ($1, $2, $3, $4, $5, $6, NULL, ...` | `contracts` / `toolaah-trade` owner: a `qty_packages` field on `TradeCreate`, bound by `create_in_tx`, then one mapping line in `wire/apply_deal.rs` |
| 2 | **`WaFlow` needs a `PgDb`.** Without `Deps.pg` there is no WA `Idem`, so `WaFlow` stays unset and `/v1/wa/*` answers 503 3004 to a right bearer. Prod always has a `PgDb`; only the pg-less test state is affected. | `crates/toolaah-core-bin/src/wire/wa_flow.rs` (by design, spec Assumption 5) | `wa_flow_wire_sets_notify_and_wa_parse_only` asserts `wa_flow.is_none()` "WaFlow: no PgDb, no Idem" (`linux.log`, `windows.log`) | none for v1; revisit if a pg-less `Idem` is ever wired |
