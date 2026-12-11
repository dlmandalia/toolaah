//! Failing fixtures, each asserted to trip its rule tag, with messages naming rule, plan, arm and
//! statement.

use crate::fixtures::{
    CLAIM_LOCK, CREDIT_INSERT, DOC_LOCK, EXCESS_INSERT, INVOICE_LINE_INSERT, INVOICE_LOCK_CURRENT,
    LINK_INSERT, NET_FULFIL, NET_LOCK, TRADE_LOCK, bad,
};
use crate::lint::{lint_plan, lock_order, rules};

const NET_UPDATE: &str =
    "UPDATE delivery_net SET status = 'CARRIED' WHERE id = $1 AND status = 'AWAIT_PICK'";
const TRADE_UPDATE: &str = "UPDATE trade SET version = version + 1 WHERE id = $1";
const TRADE_ROW_LOCK: &str = "SELECT id FROM trade WHERE id = $1 FOR UPDATE";
const NET_ROW_LOCK: &str = "SELECT id FROM delivery_net WHERE id = $1 FOR UPDATE";

#[test]
fn delivery_net_lint_fail_r3_net_update_without_trade_lock() {
    let order = lock_order();
    let plan = bad("r3_fail", &[CLAIM_LOCK, NET_UPDATE]);
    assert_eq!(rules(&order, &plan), ["trade-before-net"]);
    let msg = &lint_plan(&order, &plan)[0].msg;
    assert!(
        msg.starts_with("trade-before-net: plan r3_fail arm only: "),
        "{msg}"
    );
    assert!(msg.contains(NET_UPDATE), "{msg}");
}

#[test]
fn delivery_net_lint_fail_m11a_credit_after_excess_entry() {
    let order = lock_order();
    let plan = bad("m11a_credit", &[TRADE_LOCK, EXCESS_INSERT, CREDIT_INSERT]);
    let tags = rules(&order, &plan);
    assert!(tags.contains(&"m11a"), "{tags:?}");
    let msg = lint_plan(&order, &plan)
        .into_iter()
        .find(|f| f.rule == "m11a")
        .unwrap()
        .msg;
    assert!(
        msg.contains("plan m11a_credit arm only") && msg.contains(CREDIT_INSERT),
        "{msg}"
    );
}

#[test]
fn delivery_net_lint_fail_m11a_retouch_after_invoice_line() {
    // The UPDATE is a re-touch of the locked net, so the order rule passes it; m11a still fails.
    let order = lock_order();
    let plan = bad(
        "m11a_retouch",
        &[
            TRADE_LOCK,
            NET_LOCK,
            INVOICE_LOCK_CURRENT,
            INVOICE_LINE_INSERT,
            NET_FULFIL,
        ],
    );
    assert_eq!(rules(&order, &plan), ["m11a"]);
}

#[test]
fn delivery_net_lint_fail_m11b_trade_update_without_trade_lock() {
    let order = lock_order();
    let plan = bad("m11b", &[LINK_INSERT, TRADE_UPDATE]);
    let tags = rules(&order, &plan);
    assert!(tags.contains(&"m11b"), "{tags:?}");
    // With the single ordered trade lock first, the same UPDATE is a re-touch and passes.
    let ok = bad("m11b_ok", &[TRADE_LOCK, LINK_INSERT, TRADE_UPDATE]);
    assert!(rules(&order, &ok).is_empty());
}

#[test]
fn delivery_net_lint_fail_m4_per_row_trade_loop() {
    let order = lock_order();
    let plan = bad("m4_loop", &[TRADE_ROW_LOCK, TRADE_ROW_LOCK, NET_LOCK]);
    assert_eq!(rules(&order, &plan), ["single"]);
    let msgs: Vec<String> = lint_plan(&order, &plan)
        .into_iter()
        .map(|f| f.msg)
        .collect();
    assert!(
        msgs.iter()
            .any(|m| m.contains("second `trade` FOR UPDATE statement")),
        "{msgs:?}"
    );
    // Two ordered statements are still a loop.
    let twice = bad("m4_twice", &[TRADE_LOCK, TRADE_LOCK]);
    assert_eq!(rules(&order, &twice), ["single"]);
}

#[test]
fn delivery_net_lint_fail_net_lock_without_order_by_id() {
    let order = lock_order();
    let plan = bad("net_unordered", &[TRADE_LOCK, NET_ROW_LOCK]);
    assert_eq!(rules(&order, &plan), ["single"]);
    let msg = &lint_plan(&order, &plan)[0].msg;
    assert!(
        msg.contains("`delivery_net` FOR UPDATE without ORDER BY id"),
        "{msg}"
    );
}

#[test]
fn delivery_net_lint_fail_order_net_lock_after_doc() {
    let order = lock_order();
    let plan = bad("order_doc", &[TRADE_LOCK, DOC_LOCK, NET_LOCK]);
    let tags = rules(&order, &plan);
    assert!(tags.contains(&"order"), "{tags:?}");
    let msg = lint_plan(&order, &plan)
        .into_iter()
        .find(|f| f.rule == "order")
        .unwrap()
        .msg;
    assert!(
        msg.contains("`delivery_net` (slot") && msg.contains("after `doc`"),
        "{msg}"
    );
}

#[test]
fn delivery_net_lint_fail_unknown_table() {
    let order = lock_order();
    let plan = bad(
        "unknown",
        &[
            TRADE_LOCK,
            "INSERT INTO delivery_net_ghost (net_id) VALUES ($1)",
        ],
    );
    assert_eq!(rules(&order, &plan), ["order"]);
    let msg = &lint_plan(&order, &plan)[0].msg;
    assert!(
        msg.contains("`delivery_net_ghost` is not in lock_order.txt"),
        "{msg}"
    );
}

#[test]
fn delivery_net_lint_fail_non_sql_step() {
    let order = lock_order();
    let plan = bad(
        "non_sql",
        &[
            TRADE_LOCK,
            "DELETE FROM delivery_net_credit WHERE net_id = $1",
        ],
    );
    assert_eq!(rules(&order, &plan), ["order"]);
}
