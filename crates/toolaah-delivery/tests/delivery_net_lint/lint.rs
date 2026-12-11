//! The path-aware checker (txn §1-§2), after `toolaah-docs/tests/invoice/lint.rs` (C-R3-lint).
//!
//! Each statement is classified by table and lock mode: `SELECT .. FROM <t> .. FOR UPDATE | FOR
//! SHARE` (a `SELECT` with no `FOR` takes no lock), `INSERT INTO <t>`, `UPDATE <t>`, `SAVEPOINT` /
//! `ROLLBACK TO` (no slot) and a whole-txn `ROLLBACK`, which ends the path (23505 rollback, early
//! return). Anything else fails. `delivery_net_trade`, `_credit` and `_invoice` take the
//! `delivery_net` slot, `invoice_line` the `invoice` slot and `event` the `ledger_head` slot (the
//! head CTE). Re-touch rule: an `UPDATE <t>` after `<t> FOR UPDATE` on the same path takes no new
//! lock and is not checked for order.
//!
//! Rules on every path: `order` (the slot never goes down), `single` (at most one `trade` and one
//! `delivery_net` FOR UPDATE statement, each with `ORDER BY id`), `trade-before-net` (every UPDATE
//! or FOR UPDATE on a `delivery_net`-slot table comes after the trade lock; R-3), `m11a` (no
//! `delivery_net`-slot write after an `excess_entry`, `doc` or `invoice` write) and `m11b`
//! (`UPDATE trade` after a `delivery_net`-slot step needs the single ordered trade lock).

use std::fs;
use std::path::PathBuf;

use crate::plan::TxnPlan;

/// Lock mode of one step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    ForUpdate,
    ForShare,
    Insert,
    Update,
    Savepoint,
    RollbackTo,
    /// Whole-txn `ROLLBACK`: nothing after it runs.
    Rollback,
}

/// One locking step of a path, with its statement for messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step<'a> {
    pub table: String,
    pub mode: Mode,
    pub stmt: &'a str,
}

/// One rule violation on one path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub rule: &'static str,
    pub msg: String,
}

pub fn manifest_dir() -> PathBuf {
    // Runtime path: a shared CARGO_TARGET_DIR can reuse a test binary built in another worktree,
    // so env!("CARGO_MANIFEST_DIR") may point at a stale directory (ADR-024 R9).
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}

/// `contracts/sql/lock_order.txt`, one table per non-empty line. Fails without `delivery_net`.
pub fn lock_order() -> Vec<String> {
    let path = manifest_dir().join("../../contracts/sql/lock_order.txt");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let order: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect();
    assert!(
        order.iter().any(|t| t == "delivery_net"),
        "{}: no delivery_net slot (CR-061)",
        path.display()
    );
    order
}

fn word_after(words: &[&str], key: &str) -> Option<String> {
    let i = words.iter().position(|w| w.eq_ignore_ascii_case(key))?;
    words.get(i + 1).map(|w| {
        w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '_'))
            .to_owned()
    })
}

/// Table and mode of one statement; `Ok(None)` for an unlocked `SELECT`.
pub fn classify(stmt: &str) -> Result<Option<(String, Mode)>, String> {
    let words: Vec<&str> = stmt.split_whitespace().collect();
    let upper = words.join(" ").to_ascii_uppercase();
    let first = words
        .first()
        .map(|w| w.to_ascii_uppercase())
        .unwrap_or_default();
    let found = match first.as_str() {
        "SAVEPOINT" => Some((words.get(1).unwrap_or(&"").to_string(), Mode::Savepoint)),
        "ROLLBACK" if upper.starts_with("ROLLBACK TO") => {
            Some((words.last().unwrap_or(&"").to_string(), Mode::RollbackTo))
        }
        "ROLLBACK" if words.len() == 1 => Some(("txn".to_owned(), Mode::Rollback)),
        "INSERT" if words.get(1).is_some_and(|w| w.eq_ignore_ascii_case("INTO")) => {
            Some((word_after(&words, "INTO").unwrap_or_default(), Mode::Insert))
        }
        "UPDATE" => Some((words.get(1).unwrap_or(&"").to_string(), Mode::Update)),
        "SELECT" => {
            let table = word_after(&words, "FROM").ok_or(format!("no FROM: {stmt}"))?;
            if upper.contains(" FOR UPDATE") {
                Some((table, Mode::ForUpdate))
            } else if upper.contains(" FOR SHARE") {
                Some((table, Mode::ForShare))
            } else if upper.contains(" FOR ") {
                return Err(format!("unknown lock mode: {stmt}"));
            } else {
                None
            }
        }
        _ => return Err(format!("not a lockable SQL statement: {stmt}")),
    };
    match found {
        Some((t, _)) if t.is_empty() => Err(format!("no table: {stmt}")),
        other => Ok(other),
    }
}

/// The F8 line a table takes.
pub fn slot_name(table: &str) -> &str {
    match table {
        "delivery_net_trade" | "delivery_net_credit" | "delivery_net_invoice" => "delivery_net",
        "invoice_line" => "invoice",
        "event" => "ledger_head",
        _ => table,
    }
}

/// Slot of `table` in `order`.
pub fn slot(order: &[String], table: &str) -> Result<usize, String> {
    let name = slot_name(table);
    order
        .iter()
        .position(|t| t == name)
        .ok_or(format!("table `{table}` is not in lock_order.txt"))
}

fn is_net(table: &str) -> bool {
    slot_name(table) == "delivery_net"
}

/// m11a blockers: `excess_entry`, `doc` and `invoice` (with `invoice_line`).
fn is_bill(table: &str) -> bool {
    matches!(table, "excess_entry" | "doc" | "invoice" | "invoice_line")
}

fn writes(mode: Mode) -> bool {
    matches!(mode, Mode::Insert | Mode::Update | Mode::ForUpdate)
}

/// The statement has `ORDER BY id` (whitespace and case free).
pub fn ordered_by_id(stmt: &str) -> bool {
    let upper = stmt
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase();
    upper.match_indices("ORDER BY ID").any(|(i, m)| {
        !upper[i + m.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The steps of a path up to a whole-txn `ROLLBACK` (unlocked reads dropped). A statement that is
/// not lockable SQL is an `order` finding.
pub fn parse_path<'a>(stmts: &[&'a str]) -> Result<Vec<Step<'a>>, Finding> {
    let mut out = Vec::new();
    for s in stmts {
        match classify(s) {
            Ok(Some((_, Mode::Rollback))) => break,
            Ok(Some((table, mode))) => out.push(Step {
                table,
                mode,
                stmt: s,
            }),
            Ok(None) => {}
            Err(e) => {
                return Err(Finding {
                    rule: "order",
                    msg: e,
                });
            }
        }
    }
    Ok(out)
}

/// Every violation on one linear path, in step order.
pub fn check_path(order: &[String], path: &[Step]) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut add = |rule: &'static str, i: usize, s: &Step, why: String| {
        out.push(Finding {
            rule,
            msg: format!("step {i}: {why}: `{}`", s.stmt),
        });
    };
    let held = |i: usize, table: &str| {
        path[..i]
            .iter()
            .any(|p| p.table == table && p.mode == Mode::ForUpdate)
    };
    let trade_locks: Vec<&Step> = path
        .iter()
        .filter(|s| s.table == "trade" && s.mode == Mode::ForUpdate)
        .collect();
    let single_trade_lock = trade_locks.len() == 1 && ordered_by_id(trade_locks[0].stmt);
    let mut high: Option<(usize, &str)> = None;
    for (i, s) in path.iter().enumerate() {
        if matches!(s.mode, Mode::Savepoint | Mode::RollbackTo) {
            continue;
        }
        let retouch = s.mode == Mode::Update && held(i, &s.table);
        if !retouch {
            match slot(order, &s.table) {
                Err(e) => add("order", i, s, e),
                Ok(at) => match high {
                    Some((h, ht)) if at < h => add(
                        "order",
                        i,
                        s,
                        format!("`{}` (slot {at}) after `{ht}` (slot {h})", s.table),
                    ),
                    _ => high = Some((at, &s.table)),
                },
            }
        }
        if s.mode == Mode::ForUpdate && (s.table == "trade" || s.table == "delivery_net") {
            if !ordered_by_id(s.stmt) {
                add(
                    "single",
                    i,
                    s,
                    format!("`{}` FOR UPDATE without ORDER BY id", s.table),
                );
            }
            if held(i, &s.table) {
                add(
                    "single",
                    i,
                    s,
                    format!("second `{}` FOR UPDATE statement", s.table),
                );
            }
        }
        if is_net(&s.table) && matches!(s.mode, Mode::Update | Mode::ForUpdate) && !held(i, "trade")
        {
            add(
                "trade-before-net",
                i,
                s,
                format!("`{}` before the trade lock", s.table),
            );
        }
        if is_net(&s.table)
            && writes(s.mode)
            && path[..i]
                .iter()
                .any(|p| is_bill(&p.table) && writes(p.mode))
        {
            add(
                "m11a",
                i,
                s,
                format!("`{}` after an excess_entry, doc or invoice write", s.table),
            );
        }
        if s.table == "trade"
            && s.mode == Mode::Update
            && path[..i].iter().any(|p| is_net(&p.table))
            && !single_trade_lock
        {
            add(
                "m11b",
                i,
                s,
                "UPDATE trade after delivery_net without the single ordered trade lock".to_owned(),
            );
        }
    }
    out
}

/// Every violation of every path of `plan`; each message names the rule, plan, arm and statement.
pub fn lint_plan(order: &[String], plan: &TxnPlan) -> Vec<Finding> {
    let mut out = Vec::new();
    for (arm, path) in plan.paths() {
        let found = match parse_path(&path) {
            Ok(steps) => check_path(order, &steps),
            Err(f) => vec![f],
        };
        out.extend(found.into_iter().map(|f| Finding {
            rule: f.rule,
            msg: format!("{}: plan {} arm {arm}: {}", f.rule, plan.name, f.msg),
        }));
    }
    out
}

/// The rule tags `plan` trips, in order, deduplicated.
pub fn rules(order: &[String], plan: &TxnPlan) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for f in lint_plan(order, plan) {
        if !out.contains(&f.rule) {
            out.push(f.rule);
        }
    }
    out
}

/// Panics with every finding when `plan` has any.
pub fn assert_clean(order: &[String], plan: &TxnPlan) {
    let found = lint_plan(order, plan);
    assert!(
        found.is_empty(),
        "{}",
        found
            .iter()
            .map(|f| f.msg.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    );
}
