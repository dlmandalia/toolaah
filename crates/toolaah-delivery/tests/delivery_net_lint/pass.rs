//! Passing fixture plans (txn §2 cases) and the checker's building blocks.

use crate::fixtures::{self, LINK_INSERT, N1_STAMP, NET_LOCK, TRADE_LOCK, delivery_over};
use crate::lint::{Mode, assert_clean, classify, lint_plan, lock_order, parse_path, slot};
use crate::plan::TxnPlan;

/// The steps of one arm as `(table, mode)`.
fn steps(plan: &TxnPlan, arm: &str) -> Vec<(String, Mode)> {
    parse_path(&plan.path(arm).unwrap())
        .unwrap()
        .into_iter()
        .map(|s| (s.table, s.mode))
        .collect()
}

fn count(plan: &TxnPlan, arm: &str, stmt: &str) -> usize {
    plan.path(arm)
        .unwrap()
        .iter()
        .filter(|s| **s == stmt)
        .count()
}

#[test]
fn delivery_net_lint_slot_from_lock_order() {
    let order = lock_order();
    let at = |t: &str| slot(&order, t).unwrap();
    assert_eq!(at("delivery_net") + 1, at("excess_entry"));
    assert_eq!(at("allocation") + 1, at("delivery_net"));
    for child in [
        "delivery_net_trade",
        "delivery_net_credit",
        "delivery_net_invoice",
    ] {
        assert_eq!(at(child), at("delivery_net"), "{child}");
    }
    assert_eq!(at("invoice_line"), at("invoice"));
    assert_eq!(at("event"), at("ledger_head"));
}

#[test]
fn delivery_net_lint_handover() {
    let order = lock_order();
    let plan = fixtures::handover();
    assert_clean(&order, &plan);
    for (arm, _) in plan.paths() {
        assert!(count(&plan, arm, TRADE_LOCK) == 1, "{arm}");
    }
    // 23505 on the net key -> 2033: the whole txn rolls back right after the net INSERT.
    let lost = steps(&plan, "unique_2033");
    assert_eq!(
        lost.last().unwrap(),
        &("delivery_net".to_owned(), Mode::Insert)
    );
    assert!(
        !lost
            .iter()
            .any(|(t, _)| t == "outbox" || t == "ledger_head")
    );
    // Early return under trade X: no write at all.
    assert_eq!(
        steps(&plan, "early_return"),
        [
            ("msg_claim".to_owned(), Mode::ForUpdate),
            ("trade".to_owned(), Mode::ForUpdate)
        ]
    );
}

#[test]
fn delivery_net_lint_mixed_credit_and_new_net() {
    let order = lock_order();
    let plan = fixtures::mixed_credit_new_net();
    assert_clean(&order, &plan);
    let s = steps(&plan, "credit_then_new_net");
    let credit = s
        .iter()
        .position(|(t, _)| t == "delivery_net_credit")
        .unwrap();
    let net = s
        .iter()
        .position(|x| *x == ("delivery_net".to_owned(), Mode::Insert))
        .unwrap();
    let excess = s.iter().position(|(t, _)| t == "excess_entry").unwrap();
    assert!(credit < net && net < excess, "{s:?}");
}

#[test]
fn delivery_net_lint_multi_trade_credit() {
    let order = lock_order();
    let plan = fixtures::multi_trade_credit();
    assert_clean(&order, &plan);
    assert_eq!(count(&plan, "credit_three_members", TRADE_LOCK), 1);
    assert_eq!(count(&plan, "credit_three_members", NET_LOCK), 1);
}

#[test]
fn delivery_net_lint_m4_opposite_trade_order() {
    let order = lock_order();
    let (a, ids_a) = delivery_over("delivery_a", &[7, 3, 5]);
    let (b, ids_b) = delivery_over("delivery_b", &[5, 7, 3]);
    assert_clean(&order, &a);
    assert_clean(&order, &b);
    // Both lower to the same single ORDER BY id statement over the same sorted set.
    assert_eq!(a.path("credit"), b.path("credit"));
    assert_eq!(ids_a, [3, 5, 7]);
    assert_eq!(ids_a, ids_b);
    assert_eq!(count(&a, "credit", TRADE_LOCK), 1);
}

#[test]
fn delivery_net_lint_fix_with_link_unissued_and_issued() {
    let order = lock_order();
    let plan = fixtures::fix();
    assert_clean(&order, &plan);
    let unissued = steps(&plan, "link_unissued");
    assert!(unissued.contains(&("invoice_line".to_owned(), Mode::Insert)));
    assert!(!unissued.iter().any(|(t, _)| t == "note"));
    let issued = steps(&plan, "link_issued");
    assert!(issued.contains(&("note".to_owned(), Mode::Insert)));
    assert!(!issued.iter().any(|(t, _)| t == "invoice_line"));
    // R-3 supersede: B2 re-run once as a new statement, then 503 with no write.
    let retry = steps(&plan, "link_supersede_503");
    let b2 = retry
        .iter()
        .filter(|x| **x == ("invoice".to_owned(), Mode::ForUpdate))
        .count();
    assert_eq!(b2, 2);
}

#[test]
fn delivery_net_lint_fix_no_link() {
    let order = lock_order();
    let plan = fixtures::fix();
    assert_clean(&order, &plan);
    let s = steps(&plan, "no_link");
    assert!(
        !s.iter()
            .any(|(t, _)| ["doc", "invoice", "note", "ledger_head"].contains(&t.as_str()))
    );
    assert!(s.contains(&("ask".to_owned(), Mode::Update)));
}

#[test]
fn delivery_net_lint_link_wake() {
    let order = lock_order();
    let plan = fixtures::link_wake();
    assert_clean(&order, &plan);
    assert_eq!(plan.arms.len(), 6);
    assert_eq!(count(&plan, "wake_unissued", LINK_INSERT), 1);
}

#[test]
fn delivery_net_lint_pick_carry_and_price_diff() {
    let order = lock_order();
    let plan = fixtures::pick();
    assert_clean(&order, &plan);
    assert!(steps(&plan, "carry").contains(&("delivery_net".to_owned(), Mode::Update)));
    assert!(steps(&plan, "price_diff").contains(&("ask".to_owned(), Mode::Insert)));
}

#[test]
fn delivery_net_lint_settle_with_n1_stamp() {
    let order = lock_order();
    let plan = fixtures::settle();
    assert_clean(&order, &plan);
    assert_eq!(
        classify(N1_STAMP).unwrap(),
        Some(("trade".to_owned(), Mode::Update))
    );
    assert_eq!(count(&plan, "note", N1_STAMP), 1);
    assert_eq!(count(&plan, "zero_amount", N1_STAMP), 1);
}

#[test]
fn delivery_net_lint_r3_pass() {
    let order = lock_order();
    let plan = fixtures::r3_pass();
    assert_clean(&order, &plan);
    let s = steps(&plan, "link");
    assert_eq!(s[0], ("delivery_net_invoice".to_owned(), Mode::Insert));
    assert!(!s.iter().any(|(t, _)| t == "trade"));
    assert_eq!(s.last().unwrap().0, "event");
}

#[test]
fn delivery_net_lint_every_passing_plan_is_sql_only() {
    let order = lock_order();
    for plan in fixtures::passing() {
        assert!(lint_plan(&order, &plan).is_empty(), "{}", plan.name);
        for (arm, path) in plan.paths() {
            for s in path {
                classify(s).unwrap_or_else(|e| panic!("{} {arm}: {e}", plan.name));
            }
        }
    }
    assert!(classify("DELETE FROM delivery_net WHERE id = $1").is_err());
    assert_eq!(
        classify("SAVEPOINT net").unwrap(),
        Some(("net".to_owned(), Mode::Savepoint))
    );
    assert_eq!(
        classify("ROLLBACK TO SAVEPOINT net").unwrap(),
        Some(("net".to_owned(), Mode::RollbackTo))
    );
}
