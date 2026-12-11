# U2.61 Q-1..Q-4 real-name check

Checked against the migrations on `origin/main` before any schema was written (Lakshmana 21:26 landing
precondition; LLD `12-delta-v061-layout.md` Q-1..Q-4; ruling-0720 for Q-3). No existing column or status
replaces an added one, so nothing was dropped and there is no semantic change.

| Q | LLD name | Found on main | Mapping used in 0215 |
|---|---|---|---|
| Q-1 | "ISSUED" invoice | `0206_invoice.sql`: `invoice.status` is `RECEIVED`, `CURRENT`, `SUPERSEDED`; no `issued_at`, no `ISSUED` status | 0215 adds `invoice.issued_at timestamptz NULL`; "ISSUED" means `issued_at IS NOT NULL`. Backfill: `issued_at = created_at` for `CURRENT` and `SUPERSEDED` rows |
| Q-2 | `allocation.do_id` | `0003_trade_stock_alloc.sql` (+ `0211` `package_qty`): `allocation` has no DO column | 0215 adds `allocation.do_id bigint NULL` (no backfill, no FK); CR-060 stamps it at release |
| Q-3 | `invoice_line.invoice_id` | No migration creates `invoice_line` (only read by the 0212 trigger: `id`, `trade_id`, `rate_paise`; a stand-in in `evidence/U2.56/sql/00_prelude.sql`) | Ruling-0720: the name `invoice_line` stays and 0215 **creates** it: `id`, `invoice_id`, `trade_id`, `net_id`, `rate_paise`, `amount_p`, `created_at` |
| Q-4 | `note` kind `NET_EXTRA` | `0200_note.sql`: `note.kind` is `CN` or `DN` | `note.net_kind` is its own column (`NET_EXTRA`, `NET_SHORT`); `note.kind` stays `CN`/`DN` |

`crates/toolaah-docs/src/invoice/sql.rs` `INVOICE_LINE_INSERT` writes
`(invoice_id, trade_id, net_id, rate_paise, amount_p) ... RETURNING id`, which matches the created table.
