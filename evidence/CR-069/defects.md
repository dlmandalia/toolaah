# CR-069 defects: what the M18 Postgres extra/short side does not cover (2026-12-06)

CR-069 adds `toolaah_delivery::pg::{PgExtraShortStore, PgCarrySettleAskHook}` behind the
`postgres` feature, so `PgDelivery::new` can be built with no stand-ins and no new `Deps` field.
It owns only `crates/toolaah-delivery/src/pg/**`, `crates/toolaah-delivery/tests/pg/**` and
`evidence/CR-069/**`. The gaps below need paths, migrations or decisions outside that scope.

| # | Gap | What is missing | Owner | What unblocks it |
|---|---|---|---|---|
| a | EXTRA_BILLED leg is closed | `invoice_line` is not in any migration on main (it is created by U2.61's 0215). `PgExtraShortStore::extra_rates` and `save` run no SQL and return `VALIDATION` with detail `EXTRA_BILLING_CLOSED` (`"extra-weight billing is off until invoice_line lands (U2.61)"`) and field `delivered` / `extra_billing_unavailable`. Delivered above the trade qty, final or not, writes nothing. Test `cr069_extra_leg_fails_closed` pins it. | U2.61 | U3.32 / U2.61 turn the leg on: replace `extra_rates`/`save` with the invoice extra-weight and delivery-day rates and the `invoice_line` write, and replace the placeholder `TradeRow.rate` (`None`) and `rate_basis` (one base unit) with the real trade rate and the FR-77 basis. |
| b | `delivery_net_trade` is not on main | The CR-060 net-member read (`src/extra_short/net_member.rs`, `SELECT 1::bigint FROM delivery_net_trade ...`) runs on every FR-56 final short. The table comes from U2.61's `0214_delivery_net.sql`. On a schema from main alone a final short fails `INTERNAL` with nothing written (pinned by `cr069_main_only_schema_final_short_is_internal`). The other CR-069 final-short tests add a test-only stand-in table in `tests/pg/support.rs`. | U2.61 (0214); M18 for a code change | **Escalate for U2.00q:** the full-DB boot e2e needs U2.61's 0214 on the schema, or a CR that makes `is_net_member` tolerate the table's absence (`src/extra_short/`, not owned here). |
| c | `SqlCarrySettleAskHook` series lock fails on Postgres | `ASK_SERIES_LOCK_SQL` is `SELECT next_no FROM series ... FOR UPDATE`; `series.next_no` is `int` (sql/0004) and every `Tx::fetch_i64` decodes with `try_get::<i64>`, which accepts only `INT8`, so the statement fails `INTERNAL`. `PgCarrySettleAskHook` uses `ASK_SERIES_LOCK_BIGINT_SQL`, a copy with only `next_no::bigint` changed (test `cr069_series_lock_is_the_bigint_copy`). | M18 (`src/carry_settle_ask/hook.rs`) | Add the `::bigint` cast to `ASK_SERIES_LOCK_SQL`; then `PgCarrySettleAskHook` can reuse it. |
| d | Hook settings are not seeded | No migration seeds `fr60_delivery_jid` or `default_issuer`, and neither key is in `contracts/schemas/settings.schema.json` (0213 reads both, and raises when they are missing). `PgCarrySettleAskHook` reads them from `Settings` on every call and fails closed (`VALIDATION`, no write) while either is missing or bad (test `cr069_missing_or_bad_settings_fail_closed`). | M04 / M00 | **Escalate:** add both keys to the settings schema and seed or set them for go-live. |
| e | "Settled" is the short-close stamp only | `TradeRow.settled` is `trade.closed_short_at IS NOT NULL`. There is no settled column on main and an EXTRA_BILLED event cannot be written on main, so a prior extra bill is not counted. | U2.61 | U2.61 decides whether a prior extra bill blocks a later one and, if so, extends the read. |
| f | U2.00i row 1 is answered here | `evidence/U2.00i/defects.md` row 1 ("No Postgres `ExtraShortStore`") is now covered by `PgExtraShortStore`, with the remaining gaps in rows (a), (b) and (e) above. That file is not edited (not owned). | M18 | Read U2.00i row 1 as pointing to this file. |

## Notes

- With `--features postgres`, cargo prints `warning: unused dependency 'sqlx'` for
  `crates/toolaah-delivery/Cargo.toml`, as in U2.00i: `src/pg/` uses only the `Tx` port. It is a
  manifest warning, not a rustc or clippy warning.
- The trade unit is the commodity's current `base_unit` from the `Units` port: sql/0003 stores
  `trade.qty` at 1e-4 of the base unit, and `Tx` cannot read text.
