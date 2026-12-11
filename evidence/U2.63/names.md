# U2.63 Q-1..Q-4 real-name check

Checked on 2026-12-06 against the migrations on `origin/main` at `2c1cdaf` (U2.61 #633 and U2.62
#634 are merged, so their files are the base, not a branch). Every SQL name used in
`crates/toolaah-delivery/src/net_ask/sql.rs` is listed. Where the LLD name and the real name are the
same, the row says so.

## Q-1..Q-4 (data §1)

| Q | LLD name | Name used | Source |
|---|---|---|---|
| Q-1 | invoice "ISSUED" | `invoice.issued_at IS NOT NULL`. Not read by this unit; bill path B (U2.64 `NetBill`) owns it | `contracts/sql/0215_net_ask_event_note.sql` (`issued_at`, `trg_inv_issued_immut`) |
| Q-2 | `allocation.do_id` | not used here (U2.62 stamps it) | `contracts/sql/0215_net_ask_event_note.sql` |
| Q-3 | `invoice_line (invoice_id, net_id, amount_p)` | not written here (U2.64 `NetBill`). `ux_inv_line_net` is in the 500 + alert list of `map_error` | `contracts/sql/0215_net_ask_event_note.sql` |
| Q-4 | note `kind='NET_EXTRA'` | `note.net_kind`. Not written here (U2.64 seams). `ux_note_net_issued` is in the alert list | `contracts/sql/0215_net_ask_event_note.sql` |

## Tables and columns

| LLD name | Name used | Source |
|---|---|---|
| `delivery_net (id, status, net_e4, petis, w_e4, fix_mcx_p, fix_prem_p, fix_rate_p, commodity_id)` | same. `petis` is `int`, so it is read as `petis::bigint` | `0214_delivery_net.sql` |
| `delivery_net_trade (net_id, trade_id)` | same | `0214_delivery_net.sql` |
| `delivery_net_credit (net_id, credit_e4)` | same | `0214_delivery_net.sql` |
| `delivery_net_invoice (net_id, invoice_chain_root_id)` | same | `0214_delivery_net.sql` |
| the 8 statuses EF, EB, SP, CF, PD, ST, FU, Z | `AWAIT_FIX`, `EXTRA_BILLED`, `AWAIT_PICK`, `CARRIED`, `PRICE_DIFF_AWAIT_FIX`, `SETTLED`, `FULFILLED`, `NET_ZERO` | `0214_delivery_net.sql` status CHECK |
| `trade (id, version)` | same. `version` is `int`, so it is read as `version::bigint` | `0003_trade_stock_alloc.sql` |
| `ask (id, q_no, kind, chat_jid, payload, state, answer, answered_by, version, updated_at)` | same | `0005_ask.sql` |
| `ask.kind` `net_fix` / `carry_settle` | same | `0215_net_ask_event_note.sql` (`ask_kind_check`) |
| `ux_ask_open_net` on `(payload->>'net_id') WHERE kind IN ('carry_settle','net_fix') AND state='OPEN'` | same conflict target in `NET_FIX_ASK_INSERT_SQL` | `0215_net_ask_event_note.sql` |
| `trg_ask_answer_once` | answer written NULL to value only while OPEN. Both ask writes pin `answer IS NULL` | `0215_net_ask_event_note.sql` |
| `invoice (id, invoice_no, chain_root_id, is_current)` | same | `0206_invoice.sql` |
| `series (issuer_id, kind, fy, next_no)` | the U2.56 ASK series upsert and bump. The lock is U2.62's `next_no::bigint` form (`next_no` is `int`) | `0004_docs_vaults_templates.sql`, `crates/toolaah-delivery/src/delivery_net/sql.rs` |
| `msg_claim (key, attempt_id)` | U2.62's fence `attempt_id::bigint` (`attempt_id` is `int`; U2.62 defects.md b) | `0011_msg_claim.sql`, `crates/toolaah-delivery/src/delivery_net/sql.rs` |
| `outbox (kind, payload)`, kind `wa_reply` | same | `0012_outbox.sql` |
| `commodity (id, base_unit)` | same | `0001_unit_commodity.sql` |
| `event` `ux_event_net` | same name in the alert list | `0215_net_ask_event_note.sql` |

## Rules (P0001 messages)

| LLD name | Name used | Source |
|---|---|---|
| `toolaah:net_immut` | same (2024) | `0214_delivery_net.sql` |
| `toolaah:invoice_issued` | same (2024) | `0215_net_ask_event_note.sql` |
