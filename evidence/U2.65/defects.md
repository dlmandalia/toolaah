# U2.65 defects and notes (2026-12-06)

U2.65 owns `crates/toolaah-read/src/pending_net/**`, `crates/toolaah-read/tests/pending_net/**`,
`crates/toolaah-delivery/tests/delivery_net_lint/**` and `evidence/U2.65/`.

## Q-1..Q-4 name check (requirement 7)

The branch is on `origin/main` at 571911c, which has U2.61's migrations. Every name in
`NET_TERM_SQL` was checked against them; none differs from `12-delta-v061-data.md` §1, so no
mapping is needed. `pending_net_sql_names_match_u261_migrations` pins this.

| `NET_TERM_SQL` reads | LLD (data §1) | Migration on the branch |
|---|---|---|
| `delivery_net.id`, `delivery_net.status` | same | `0214_delivery_net.sql` `CREATE TABLE delivery_net (id bigserial ..., status text ...)` |
| live statuses `AWAIT_PICK`, `CARRIED`, `PRICE_DIFF_AWAIT_FIX` | `ix_dn_live` | `0214` `ix_dn_live ... WHERE status IN ('AWAIT_PICK', 'CARRIED', 'PRICE_DIFF_AWAIT_FIX')` |
| `delivery_net_trade.net_id`, `.trade_id` | same | `0214` `CREATE TABLE delivery_net_trade (net_id ..., trade_id ...)` |
| `delivery_net_alloc_v.trade_id`, `.alloc_e4` | same | `0217_delivery_net_alloc_v.sql` `CREATE VIEW delivery_net_alloc_v (net_id, trade_id, alloc_e4)` |
| `trade_delivery_v.delivered_qty`, `.trade_id` | unchanged | `0216_trade_delivery_v_net.sql` (10 columns kept) |
| `trade.qty`, `.void`, `.counterparty_id`, `.side`, `.commodity_id`, `.promised_date` | unchanged | as `pending_delivery/report.sql` |

`delivery_net_alloc_v` has one row per (net, member); `NET_TERM_SQL` sums `alloc_e4` per
`trade_id` before the join, so a trade in two live nets is not counted twice.

## m11c pinned list (requirement 16)

The scan of `crates/*/src/**/*.rs` and `contracts/sql/**/*.sql` on 571911c finds five
`UPDATE ask SET state = 'EXPIRED'` statements:

| File | Statement (where clause) | m11c |
|---|---|---|
| `crates/toolaah-delivery/src/delivery_net/sql.rs` `NET_ASK_EXPIRE_SQL` | `kind='carry_settle' AND payload->>'net_id'=$1::text AND state='OPEN'` | passes: txn §3 step 9 credit expire under `delivery_net/` |
| `crates/toolaah-delivery/src/carry_settle_ask/hook.rs` `EXPIRE_CARRY_SETTLE_ASK_ON_FILL_SQL` | `kind = 'carry_settle' AND payload->>'trade_id' = $1 AND state = 'OPEN'` | pinned |
| `crates/toolaah-notes/src/store.rs` `ASK_EXPIRE` | `id = $1 AND state = 'OPEN'` | pinned |
| `crates/toolaah-outbox/src/booking_post/txn/ack_post.rs` | `claim_key = $1 AND state = 'OPEN'` | pinned |
| `crates/toolaah-outbox/src/booking_post/txn/ask_answer.rs` | `claim_key = $1 AND state = 'OPEN'` | pinned |

The four pinned entries are in `PINNED` in `crates/toolaah-delivery/tests/delivery_net_lint/m11c.rs`,
each commented "pre-existing; CR-063 adds the guard". The list can only shrink: an entry that no
longer matches a statement in source fails the test. The `/// C-2 CAS` doc comment in
`crates/toolaah-notes/src/settle.rs` is a comment line and is skipped.

### D1: adding the guard to the pinned statements is CR-063

CR-063 owns `kind NOT IN ('carry_settle','net_fix')` on those statements; each one it fixes must be
dropped from `PINNED` in the same change. The per-trade v053 `carry_settle` expire in
`carry_settle_ask/hook.rs` can never carry that guard literally (it expires a `carry_settle` ask);
whether it should be exempt instead is for Lakshmana or CR-063 to decide.

### Note: step 9 match

The real step 9 statement also sets `version` and `updated_at`. The checker accepts a SET clause
that starts with `state='EXPIRED'` and requires the WHERE clause to be exactly
`kind='carry_settle' AND payload->>'net_id'=$<name>::text AND state='OPEN'` (normalised), and only
under `crates/toolaah-delivery/src/delivery_net/`.

## D2: the lint uses LLD fixtures, not the landed code

U2.62-U2.64 code (`crates/toolaah-delivery/src/delivery_net/`, `net_ask/`,
`crates/toolaah-docs/src/net_invoice_link/`) landed on main before this build. Per the spec, the
lint checks fixture plans modelled on txn §3 and txn2 §1-§5 and does not point at those paths;
`crates/toolaah-delivery/tests/delivery_net/paths.rs` already checks the landed delivery txn's
step order. Pointing this lint at the real plans is a follow-up outside these owned paths.
