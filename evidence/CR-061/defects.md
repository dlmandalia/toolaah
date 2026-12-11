# CR-061 defects: in-code copies of the F8 lock order outside `owned_paths`

Base: origin/main 80697a2. CR-061 owns `contracts/sql/lock_order.txt` and `evidence/CR-061/**`.
Inserting `delivery_net` after `allocation` (22 -> 23 lines) turned four workspace tests red,
because four files keep their own copy or count of the list. Per the CR text ("narrow
lock_order count/array exception as U2.50 / U2.46"), each is updated minimally: one
`"delivery_net"` entry after `"allocation"` and/or `22` -> `23`. No other logic changed.

| # | File | Red test before the fix | Minimal change |
|---|---|---|---|
| a | `crates/toolaah-db/src/db/lock_order.rs` | `toolaah-db --lib db::lock_order::tests::lock_order_matches_contract_file` | `LOCK_ORDER: [&str; 23]`, `"delivery_net"` after `"allocation"` |
| b | `crates/toolaah-notes/src/settle.rs` | `toolaah-notes --test lock_order canonical_list_keeps_w0_order` (`delivery_net missing from LOCK_ORDER`) | `LOCK_ORDER: [&str; 23]`, `"delivery_net"` after `"allocation"` |
| c | `crates/toolaah-notes/tests/lock_order.rs` | same test (`LOCK_ORDER.len() == 22`) | `22` -> `23` |
| d | `crates/toolaah-outbox/tests/booking_post/lint_lock_order.rs` | `booking_post_lock_order_txt_is_read_from_contracts` (`order.len() == 22`) | `22` -> `23` |
| e | `crates/toolaah-outbox/tests/handoff/lint.rs` | `toolaah-outbox --test handoff lock_order::f8_matches_lock_order_txt` | `F8: [&str; 23]`, `"delivery_net"` after `"allocation"` |

Red run: `cargo test --workspace --locked --no-fail-fast` with only `lock_order.txt` changed
ended `error: 4 targets failed` (exit 101), and the failing tests were exactly the four above.
Green: see `linux.log`.

Not changed (logged only):

| # | Gap | Why left alone |
|---|---|---|
| f | `evidence/U2.50/check_sql.sh` (`LOCK_ORDER_NAMES`, check `lock_order_22_and_tables_exist`), `evidence/U2.46/check_sql.sh` (18-line list), `evidence/U0.5/check_sql.sh`, `evidence/U0.13/check_sql.sh` pin older lists | Historical per-unit evidence scripts; `factory/checks.sh` does not run them and U2.46/U0.13 were already stale against the 22-line file. Another unit's evidence is not CR-061's to rewrite. |
| g | No `delivery_net` table exists yet, and no lint maps `delivery_net_trade`, `delivery_net_credit`, `delivery_net_invoice` -> `delivery_net` | CR-061 scope is the slot only; the map and the lint cases (including the R-3 exception) belong to U2.65 (`12-delta-v061-txn.md` §2). The slot does not break any current check: `check_lock_order` and the scanners compare ranks, and no txn locks `delivery_net` yet. |
