# CR-159 (D-639): store the WA peti count in trade.qty_packages

Issue #865, the follow-up from `evidence/CR-158/defects.md` row 1. Run logs: `linux.log`
(`bash evidence/CR-159/run.sh linux`) and `windows.log` (the same script launched from the
Windows host into WSL2), against the compose.test.yml `db` profile (127.0.0.1:55432, primary
with its streaming sync standby `vps`). `red.log` holds the two AC8 red cases.

## What changed

- `contracts/ports/src/dto.rs`: `TradeCreate.qty_packages: Option<u32>` after `qty`, `None` in
  `TradeCreate::new`. No other caller changed: the only struct literal is in `new`.
- `crates/toolaah-trade/src/create/in_tx.rs`: `INSERT_SQL` binds `qty_packages` as
  `CASE WHEN $7 THEN $8 END` (the `opt` Bool-plus-value form, from `i64::from(u32)`); every later
  placeholder moved up by 2 (`$9`..`$36`). The SQL stays a `&'static str`; the count is never
  formatted into it. The `trade.create` after-image is still `AFTER_SQL` on the written row.
- `crates/toolaah-core-bin/src/wire/apply_deal.rs`: `Booking::trade` sets
  `body.qty_packages = Some(self.peti)`; module doc mapping and v1 limits updated;
  `apply_deal_trade_create_mapping` expects `Some(1)`.
- REST (`crates/toolaah-trade/src/pg/write.rs`) is unchanged and still writes NULL, so
  `pg_create_in_tx_same_row_as_rest` keeps `qty_packages = None` bodies and still passes.

## Tests

| Test | Checks |
|---|---|
| `in_tx::pg_create_in_tx_qty_packages_some_is_stored` | `Some(2)`: column 2, `event.after` has `"qty_packages": 2`, equals `to_jsonb(t)::text` and `created.event.after` |
| `in_tx::pg_create_in_tx_qty_packages_none_is_null` | `None`: column NULL, `"qty_packages": null`, same image checks |
| `wire_wa_flow_booking_stores_peti_count` | "1 peti -400 Usha Jwels" -> `qty_packages` 1, `qty` 300000; "3 peti -400 Usha Jwels" -> 3, 900000; event `after->>'qty_packages'` matches |

## Red (red.log)

- Bind reverted to `NULL`: `pg_create_in_tx_qty_packages_some_is_stored` fails (`None` vs
  `Some(2)`) and `wire_wa_flow_booking_stores_peti_count` fails (`(None, 300000)` vs
  `(Some(1), 300000)`). The `None` case passes there, as it should: it guards the NULL path.
- Mapping line removed: `wire_wa_flow_booking_stores_peti_count` and
  `apply_deal_trade_create_mapping` fail.

## Readers

WA trades now carry a real count where they had NULL. `pg/rows.rs`, `fix_cancel`
(`FixCancelView.qty_packages`) and `toolaah-alloc` `pg/path_b.rs` already read the column as
`Option<u32>`. No defect found, so there is no `defects.md`.
