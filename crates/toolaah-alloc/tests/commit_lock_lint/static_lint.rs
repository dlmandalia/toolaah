//! The lint on the unmodified `commit.rs` (must pass) and on five modified copies (each must fail
//! with its rule message).

use crate::lint::{
    BAR_SORT, COMMIT_RS, Finding, Mode, TRADE_SORT, check_lock_order, classify, lint_source,
    lock_order, rank,
};

/// A test-local `SELECT .. FOR UPDATE` const declared just before the `type CandidateRow` line.
const DECL_AT: &str = "type CandidateRow";
/// The `lock_trades` call in `save`.
const LOCK_CALL: &str = "        lock_trades(tx, rows).await?;\n";
/// The end of `save`, after the insert loop.
const SAVE_END: &str = "        Ok(saved)\n";

/// `src` with the one `from` replaced by `to`; fails when `from` is gone, so no fixture is vacuous.
fn edit(src: &str, from: &str, to: &str) -> String {
    assert_eq!(
        src.matches(from).count(),
        1,
        "fixture anchor `{from}` must occur once in commit.rs"
    );
    src.replacen(from, to, 1)
}

/// `src` with a new `const name: &str = sql;` before `type CandidateRow`.
fn with_const(src: &str, name: &str, sql: &str) -> String {
    edit(
        src,
        DECL_AT,
        &format!("const {name}: &str = \"{sql}\";\n\n{DECL_AT}"),
    )
}

fn findings(src: &str) -> Vec<Finding> {
    lint_source(&lock_order(), src).1
}

/// The one finding of `rule`, or a panic listing all of them.
fn finding(src: &str, rule: &str) -> String {
    let all = findings(src);
    all.iter()
        .find(|f| f.rule == rule)
        .map(|f| f.msg.clone())
        .unwrap_or_else(|| panic!("no `{rule}` finding: {all:?}"))
}

#[test]
fn commit_lock_lint_save_passes() {
    let order = lock_order();
    let (steps, found) = lint_source(&order, COMMIT_RS);
    assert!(found.is_empty(), "commit.rs: {found:?}");
    let seq: Vec<(&str, &str, Mode)> = steps
        .iter()
        .map(|s| (s.konst.as_str(), s.table.as_str(), s.mode))
        .collect();
    assert_eq!(
        seq,
        [
            ("TRADE_FOR_SHARE", "trade", Mode::ForShare),
            ("INSERT", "allocation", Mode::Insert),
            ("INSERT_NO_PACKAGE", "allocation", Mode::Insert),
        ],
        "save steps"
    );
    let (trade, allocation) = (rank(&order, "trade"), rank(&order, "allocation"));
    assert!(
        trade.is_some() && trade < allocation,
        "trade rank {trade:?}, allocation rank {allocation:?}"
    );
}

#[test]
fn commit_lock_lint_lock_order_is_read_from_the_file() {
    let order = lock_order();
    assert!(!order.is_empty(), "lock_order.txt is empty");
    assert!(order.iter().all(|t| !t.is_empty() && t.trim() == t));
    assert_eq!(rank(&order, "ghost_table"), None);
}

#[test]
fn commit_lock_lint_classifier() {
    let c = |s| classify(s).unwrap();
    assert_eq!(
        c("SELECT version::bigint FROM trade WHERE id = $1 FOR SHARE"),
        Some(("trade".into(), Mode::ForShare))
    );
    assert_eq!(
        c("SELECT 1 FROM bar WHERE id = $1 FOR KEY SHARE"),
        Some(("bar".into(), Mode::ForKeyShare))
    );
    assert_eq!(
        c("SELECT 1 FROM trade WHERE id = $1 FOR NO KEY UPDATE"),
        Some(("trade".into(), Mode::ForNoKeyUpdate))
    );
    assert_eq!(
        c("SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE"),
        Some(("ledger_head".into(), Mode::ForUpdate))
    );
    assert_eq!(
        c("INSERT INTO allocation (bar_id) VALUES ($1)"),
        Some(("allocation".into(), Mode::Insert))
    );
    assert_eq!(
        c("UPDATE trade SET version = version + 1 WHERE id = $1"),
        Some(("trade".into(), Mode::Update))
    );
    assert_eq!(
        c("DELETE FROM outbox WHERE id = $1"),
        Some(("outbox".into(), Mode::Delete))
    );
    assert_eq!(c("SELECT pg_backend_pid()::bigint"), None);
    assert!(classify("VACUUM trade").is_err());
}

#[test]
fn commit_lock_lint_check_lock_order_rule() {
    let order = lock_order();
    let s = |t: &str, k| (t.to_owned(), k);
    assert!(
        check_lock_order(&order, &[s("trade", 1), s("trade", 2), s("allocation", 1)]).is_empty()
    );
    let bad = check_lock_order(&order, &[s("allocation", 5), s("trade", 1)]);
    assert_eq!(bad.len(), 1, "{bad:?}");
    assert!(
        bad[0].contains("(trade, 1) rank 3 after (allocation, 5) rank 6"),
        "{bad:?}"
    );
    assert_eq!(
        check_lock_order(&order, &[s("trade", 2), s("trade", 2)]).len(),
        1
    );
    assert_eq!(
        check_lock_order(&order, &[s("bar", 3), s("bar", 2)]).len(),
        1
    );
    assert!(check_lock_order(&order, &[s("ghost_table", 1)])[0].contains("unknown table"));
}

#[test]
fn commit_lock_lint_fail_a_ledger_head_lock_before_trade() {
    let src = with_const(
        COMMIT_RS,
        "LEDGER_HEAD_LOCK",
        "SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE",
    );
    let src = edit(
        &src,
        LOCK_CALL,
        &format!("        tx.fetch_i64(LEDGER_HEAD_LOCK, &[]).await?;\n{LOCK_CALL}"),
    );
    let msg = finding(&src, "order");
    assert_eq!(
        msg,
        "order: TRADE_FOR_SHARE ForShare on trade (rank 3) after LEDGER_HEAD_LOCK ForUpdate on \
         ledger_head (rank 26)"
    );
}

#[test]
fn commit_lock_lint_fail_b_trade_update_after_allocation_insert() {
    let src = with_const(
        COMMIT_RS,
        "TRADE_BUMP",
        "UPDATE trade SET version = version + 1 WHERE id = $1",
    );
    let src = edit(
        &src,
        SAVE_END,
        &format!("        tx.execute(TRADE_BUMP, &[]).await?;\n{SAVE_END}"),
    );
    let msg = finding(&src, "order");
    assert_eq!(
        msg,
        "order: TRADE_BUMP Update on trade (rank 3) after INSERT_NO_PACKAGE Insert on allocation \
         (rank 6)"
    );
}

#[test]
fn commit_lock_lint_fail_c_unknown_table() {
    let src = with_const(
        COMMIT_RS,
        "GHOST_LOCK",
        "SELECT id FROM ghost_table WHERE id = $1 FOR UPDATE",
    );
    let src = edit(
        &src,
        SAVE_END,
        &format!("        tx.fetch_i64(GHOST_LOCK, &[]).await?;\n{SAVE_END}"),
    );
    let msg = finding(&src, "unknown");
    assert_eq!(
        msg,
        "unknown: GHOST_LOCK touches table `ghost_table`, which is not in lock_order.txt"
    );
}

#[test]
fn commit_lock_lint_fail_d_no_trade_sort() {
    let src = edit(COMMIT_RS, &format!("    wanted.{TRADE_SORT};\n"), "");
    let msg = finding(&src, "sort-trade");
    assert_eq!(
        msg,
        "sort-trade: lock_trades has no `sort_unstable()` before TRADE_FOR_SHARE (trade ForShare)"
    );
}

#[test]
fn commit_lock_lint_fail_e_no_bar_sort() {
    let src = edit(COMMIT_RS, &format!("        ordered.{BAR_SORT};\n"), "");
    let msg = finding(&src, "sort-bar");
    assert_eq!(
        msg,
        "sort-bar: save has no `sort_unstable_by_key(|r| r.bar_id)` before INSERT (allocation \
         Insert)"
    );
}
