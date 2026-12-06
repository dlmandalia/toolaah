# U2.62 Q-1..Q-4 real-name check

Done before any SQL was written. I read the merged U2.61 migrations on `origin/main` (PR #633,
merge `64fb6be`) and checked them against the binding LLD (`12-delta-v061-data.md` §1,
`-guards.md` §1, `-api.md` §2). Every name the delivery txn uses matches, so nothing was renamed or
dropped, and there is no semantic change.

| Name used in `src/delivery_net/` | LLD name | Merged name (file) |
|---|---|---|
| net table | `delivery_net` | `delivery_net` (`0214_delivery_net.sql`) |
| member table | `delivery_net_trade` | `delivery_net_trade`, PK `(net_id, trade_id)` (0214) |
| credit table | `delivery_net_credit` | `delivery_net_credit`, PK `(net_id, trade_id, receipt_id)`; `receipt_id bigint NOT NULL`, no FK (0214) |
| invoice link table | `delivery_net_invoice` | `delivery_net_invoice`, PK `net_id`, column `invoice_chain_root_id` (0214) |
| net key (2033 authority) | `delivery_net_do_party_side_commodity_key` | `CONSTRAINT delivery_net_do_party_side_commodity_key UNIQUE (do_id, party_id, side, commodity_id)` (0214) |
| net columns | `do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status, created_xid` | same (0214); `petis` is `int` (the INSERT binds `$5::int`) |
| member columns | `net_id, trade_id, petis, w_e4, d_e4, resid_e4` | same (0214); `petis` is `int` (`$3::int`) |
| net statuses | Z / EF / EB / SP / CF / PD / ST / FU | `NET_ZERO`, `AWAIT_FIX`, `EXTRA_BILLED`, `AWAIT_PICK`, `CARRIED`, `PRICE_DIFF_AWAIT_FIX`, `SETTLED`, `FULFILLED` (0214 CHECK) |
| one OPEN net ask | `ux_ask_open_net` | `CREATE UNIQUE INDEX ux_ask_open_net ON ask ((payload->>'net_id')) WHERE kind IN ('carry_settle', 'net_fix') AND state = 'OPEN'` (`0215_net_ask_event_note.sql`). `NET_ASK_INSERT_SQL` uses exactly this conflict target |
| net ask kind | `ask.kind = 'net_fix'` | `ask_kind_check` adds `net_fix` (0215); `ask_net_or_trade_key_check` needs exactly one of `net_id` / `trade_id`, so the payload is `{net_id}` |
| Q-2 DO stamp | `allocation.do_id` | `allocation.do_id bigint NULL`, no FK, no backfill (0215) |
| `trg_dn_insert` / `trg_dnt_member` / `trg_dnc_cap` / `trg_dn_transition` message | `toolaah:net_immut` | `RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:net_immut'` (0214) |
| `trg_dn_sums` message | `toolaah:net_sums` | `MESSAGE = 'toolaah:net_sums'`, deferred constraint trigger (0214) |
| 0209 guard | 2028 | `'2028 TRADE_CLOSED_SHORT: trade % is closed short (FR-159)'` (`0209_trade_delivery_closed_short.sql`) |
| pending view | `trade_delivery_v.delivered_qty` | unchanged from 0209 in `0216_trade_delivery_v_net.sql` (`pending` subtracts `resid_e4`) |
| invoice chain | "the DO's invoice chain" | `invoice.chain_root_id` of the `is_current` row for (`party_id`, `do_id`) (`0206_invoice.sql`) |
| Q-1 `invoice.issued_at` | ISSUED = `issued_at IS NOT NULL` | present (0215); not read or written by this unit |
| Q-3 `invoice_line.invoice_id` | `invoice_line` | created by 0215; not written by this unit (it belongs to the FR-55 seam implementation) |
| Q-4 `note.net_kind` | separate from `note.kind` | present (0215); not written by this unit |

Two int columns need a `::bigint` cast, because `Tx::fetch_i64` decodes only `bigint`.
`msg_claim.attempt_id` is read by `MSG_CLAIM_FENCE_SQL` (`attempt_id::bigint`) and
`series.next_no` by `ASK_SERIES_LOCK_SQL` (`next_no::bigint`). The column names are the same; only
the cast is new (see `defects.md` b).
