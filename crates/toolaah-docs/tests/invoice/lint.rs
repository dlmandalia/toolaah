//! Path-aware F8 lock-order lint, C-R3-lint (04-lld/09-delta-v048-txn.md header and §8).
//!
//! The order is read from `contracts/sql/lock_order.txt` at test time; no copy is kept here. A txn
//! is linearized as prefix + one arm + suffix; sibling arms are never joined. Each statement is
//! classified by table and lock mode:
//! - `SELECT .. FROM <t> .. FOR UPDATE | FOR SHARE` (a `SELECT` with no `FOR` takes no lock),
//! - `INSERT INTO <t>`, `UPDATE <t>`,
//! - `SAVEPOINT` / `ROLLBACK TO`, which carry no slot.
//!
//! Anything else (`DELETE`, a network call, any non-SQL step) fails. `dest_jid` maps to the
//! `setting` slot, and `invoice_line` and `invoice_bar` (CR-082) to the `invoice` slot (F8
//! doc→invoice). A table not in the file fails. Along one path the slot index never decreases.
//!
//! Re-touch rule: an `UPDATE <t>` after `<t> FOR UPDATE` on the same path writes rows the path
//! already holds, so it takes no new lock and is not checked for order. This is the handoff
//! UPDATE of the locked outbox row (txn.md §5) and the confirm CAS on the two locked invoice rows
//! after the `invoice_bind_prompt` check (txn.md §3, R2-3). An UPDATE with no earlier `FOR UPDATE`
//! on its table is ordered like any other step. That the UPDATE hits only the locked rows is the
//! txn's contract (its `WHERE id =` is a locked id); U3.30's `pg_locks` tests check it on Postgres.

use std::fs;
use std::path::PathBuf;

use toolaah_docs::invoice::{
    Arm, BIND_PROMPT_PLAN, CONFIRM_UI_PLAN, CONFIRM_WA_PLAN, FIRST_CURRENT_PLAN, INGEST_PLAN,
    NET_LINE_PLAN, PLANS, TxnPlan, sql,
};

/// Lock mode of one step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    ForUpdate,
    ForShare,
    Insert,
    Update,
    Savepoint,
    RollbackTo,
}

/// One step of a path the lint checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LintStep {
    pub table: String,
    pub mode: Mode,
}

fn manifest_dir() -> PathBuf {
    // Runtime path: a shared CARGO_TARGET_DIR can reuse a test binary built in another worktree,
    // so env!("CARGO_MANIFEST_DIR") may point at a stale directory.
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}

/// `contracts/sql/lock_order.txt`, one table per non-empty line.
pub fn lock_order() -> Vec<String> {
    let path = manifest_dir().join("../../contracts/sql/lock_order.txt");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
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
    let upper = stmt.to_ascii_uppercase();
    let first = words
        .first()
        .map(|w| w.to_ascii_uppercase())
        .unwrap_or_default();
    let found = match first.as_str() {
        "SAVEPOINT" => Some((words.get(1).unwrap_or(&"").to_string(), Mode::Savepoint)),
        "ROLLBACK" if upper.starts_with("ROLLBACK TO") => {
            Some((words.last().unwrap_or(&"").to_string(), Mode::RollbackTo))
        }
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

/// Slot of `table` in `order`; `dest_jid` uses the `setting` slot, and `invoice_line` and
/// `invoice_bar` the `invoice` slot.
pub fn slot(order: &[String], table: &str) -> Result<usize, String> {
    let name = match table {
        "dest_jid" => "setting",
        "invoice_line" | "invoice_bar" => "invoice",
        _ => table,
    };
    order
        .iter()
        .position(|t| t == name)
        .ok_or(format!("table `{table}` is not in lock_order.txt"))
}

/// Checks one linear path.
pub fn check_path(order: &[String], path: &[LintStep]) -> Result<(), String> {
    let mut high: Option<(usize, &str)> = None;
    for (i, s) in path.iter().enumerate() {
        if matches!(s.mode, Mode::Savepoint | Mode::RollbackTo) {
            continue;
        }
        let retouch = s.mode == Mode::Update
            && path[..i]
                .iter()
                .any(|p| p.table == s.table && p.mode == Mode::ForUpdate);
        if retouch {
            continue;
        }
        let at = slot(order, &s.table)?;
        if let Some((h, ht)) = high
            && at < h
        {
            return Err(format!(
                "step {i}: `{}` (slot {at}) after `{ht}` (slot {h})",
                s.table
            ));
        }
        if high.is_none_or(|(h, _)| at >= h) {
            high = Some((at, &s.table));
        }
    }
    Ok(())
}

/// The lint steps of SQL statements (unlocked reads dropped).
pub fn parse_path(stmts: &[&str]) -> Result<Vec<LintStep>, String> {
    let mut out = Vec::new();
    for s in stmts {
        if let Some((table, mode)) = classify(s)? {
            out.push(LintStep { table, mode });
        }
    }
    Ok(out)
}

/// Lints every linear path of `plan`.
pub fn lint_plan(order: &[String], plan: &TxnPlan) -> Result<(), String> {
    for (arm, path) in plan.paths() {
        check_path(order, &parse_path(&path)?)
            .map_err(|e| format!("{} arm {arm}: {e}", plan.name))?;
    }
    Ok(())
}

fn decl(table: &str, mode: Mode) -> LintStep {
    LintStep {
        table: table.to_owned(),
        mode,
    }
}

fn locked_tables(plan: &TxnPlan, arm: &str) -> Vec<(String, Mode)> {
    parse_path(&plan.path(arm).unwrap())
        .unwrap()
        .into_iter()
        .filter(|s| !matches!(s.mode, Mode::Savepoint | Mode::RollbackTo))
        .map(|s| (s.table, s.mode))
        .collect()
}

#[test]
fn invoice_lock_lint_ingest() {
    let order = lock_order();
    lint_plan(&order, &INGEST_PLAN).unwrap();
    assert_eq!(INGEST_PLAN.arms.len(), 2);
    assert_eq!(
        locked_tables(&INGEST_PLAN, "with_booking"),
        [
            ("trade".to_owned(), Mode::ForShare),
            ("invoice".to_owned(), Mode::Insert),
            ("invoice_bar".to_owned(), Mode::Insert),
            ("ledger_head".to_owned(), Mode::ForUpdate),
        ]
    );
    assert_eq!(
        slot(&order, "invoice_bar").unwrap(),
        slot(&order, "invoice").unwrap()
    );
}

/// CR-082 pack (ADR-024 amended 07-12 06:45 item 2, F8 / ADR-017): trade FOR UPDATE, allocation,
/// delivery_net, excess_entry, doc, doc_version, invoice FOR UPDATE, series, then the `do_id`
/// UPDATE of the locked invoice row (a re-touch). M16 skips the slots it does not touch.
fn pack_f8() -> Vec<LintStep> {
    vec![
        decl("trade", Mode::ForUpdate),
        decl("allocation", Mode::ForUpdate),
        decl("delivery_net", Mode::ForUpdate),
        decl("excess_entry", Mode::ForUpdate),
        decl("doc", Mode::Insert),
        decl("doc_version", Mode::Insert),
        decl("invoice", Mode::ForUpdate),
        decl("series", Mode::ForUpdate),
        decl("invoice", Mode::Update),
    ]
}

#[test]
fn invoice_lock_lint_pack_f8_declared() {
    let order = lock_order();
    check_path(&order, &pack_f8()).unwrap();
    // Skipping the untouched slots keeps the order.
    let skipped: Vec<LintStep> = pack_f8()
        .into_iter()
        .filter(|s| !["allocation", "delivery_net", "excess_entry"].contains(&s.table.as_str()))
        .collect();
    check_path(&order, &skipped).unwrap();
}

#[test]
fn invoice_lock_lint_pack_f8_negative_delivery_net_after_invoice() {
    let mut path = pack_f8();
    path.insert(7, decl("delivery_net", Mode::ForUpdate));
    let err = check_path(&lock_order(), &path).unwrap_err();
    assert!(err.contains("delivery_net"), "{err}");
}

#[test]
fn invoice_lock_lint_pack_f8_negative_invoice_before_doc_version() {
    let mut path = pack_f8();
    path.swap(5, 6);
    let err = check_path(&lock_order(), &path).unwrap_err();
    assert!(err.contains("doc_version"), "{err}");
}

#[test]
fn invoice_lock_lint_pack_f8_negative_stamp_without_lock() {
    let path: Vec<LintStep> = pack_f8()
        .into_iter()
        .filter(|s| !(s.table == "invoice" && s.mode == Mode::ForUpdate))
        .collect();
    let err = check_path(&lock_order(), &path).unwrap_err();
    assert!(err.contains("invoice"), "{err}");
}

#[test]
fn invoice_lock_lint_first_current_both_arms() {
    let order = lock_order();
    lint_plan(&order, &FIRST_CURRENT_PLAN).unwrap();
    let ok = parse_path(&FIRST_CURRENT_PLAN.path("savepoint_success").unwrap()).unwrap();
    let lost = parse_path(&FIRST_CURRENT_PLAN.path("unique_rollback").unwrap()).unwrap();
    check_path(&order, &ok).unwrap();
    check_path(&order, &lost).unwrap();
    assert!(ok.iter().any(|s| s.mode == Mode::Savepoint));
    assert!(!ok.iter().any(|s| s.mode == Mode::RollbackTo));
    let rb = lost
        .iter()
        .position(|s| s.mode == Mode::RollbackTo)
        .unwrap();
    assert_eq!(lost[rb + 1].table, "outbox");
    // The rollback arm takes no second invoice lock.
    let invoice_locks = lost
        .iter()
        .filter(|s| s.table == "invoice" && s.mode == Mode::ForUpdate)
        .count();
    assert_eq!(invoice_locks, 1);
}

#[test]
fn invoice_lock_lint_wa_confirm_starts_at_msg_claim() {
    let order = lock_order();
    lint_plan(&order, &CONFIRM_WA_PLAN).unwrap();
    for (_, path) in CONFIRM_WA_PLAN.paths() {
        let steps = parse_path(&path).unwrap();
        assert_eq!(steps[0], decl("msg_claim", Mode::ForUpdate));
    }
}

#[test]
fn invoice_lock_lint_ui_confirm_starts_after_msg_claim() {
    let order = lock_order();
    lint_plan(&order, &CONFIRM_UI_PLAN).unwrap();
    for (_, path) in CONFIRM_UI_PLAN.paths() {
        let steps = parse_path(&path).unwrap();
        assert!(steps.iter().all(|s| s.table != "msg_claim"));
        assert_ne!(steps[0].table, "msg_claim");
        assert!(["trade", "invoice"].contains(&steps[0].table.as_str()));
    }
}

#[test]
fn invoice_lock_lint_fr156_prompt() {
    let order = lock_order();
    lint_plan(&order, &BIND_PROMPT_PLAN).unwrap();
    for (_, path) in BIND_PROMPT_PLAN.paths() {
        let inv: Vec<Mode> = parse_path(&path)
            .unwrap()
            .into_iter()
            .filter(|s| s.table == "invoice")
            .map(|s| s.mode)
            .collect();
        assert_eq!(
            inv,
            [Mode::ForShare],
            "FR-156 prompt: invoice FOR SHARE only, no CAS"
        );
    }
    let steps = parse_path(&BIND_PROMPT_PLAN.path("new_prompt").unwrap()).unwrap();
    assert!(steps.contains(&decl("invoice_bind_prompt", Mode::Insert)));
}

// txn.md §4 escalate: ask FOR UPDATE (CAS) -> banner INSERT -> outbox INSERT -> ledger_head.
#[test]
fn invoice_lock_lint_escalate_declared() {
    let path = [
        decl("ask", Mode::ForUpdate),
        decl("ask", Mode::Update),
        decl("banner", Mode::Insert),
        decl("outbox", Mode::Insert),
        decl("ledger_head", Mode::ForUpdate),
    ];
    check_path(&lock_order(), &path).unwrap();
}

// txn.md §7 allowlist / dest_jid write (removal): booking_post FOR SHARE -> dest_jid at the setting
// slot -> ledger_head.
#[test]
fn invoice_lock_lint_allowlist_removal_declared() {
    let path = [
        decl("booking_post", Mode::ForShare),
        decl("dest_jid", Mode::Update),
        decl("ledger_head", Mode::ForUpdate),
    ];
    check_path(&lock_order(), &path).unwrap();
}

// txn.md §5 handoff (N1, R2-1): unlocked read, outbox row locked (SKIP LOCKED), dest_jid FOR SHARE
// at the setting slot, then one UPDATE NEW -> CLAIMED on the already-locked outbox row; the
// UNKNOWN arm adds CLAIMED -> UNKNOWN on that same row. Both updates are re-touches.
#[test]
fn invoice_lock_lint_handoff_declared() {
    let order = lock_order();
    let claim = [
        decl("outbox", Mode::ForUpdate),
        decl("dest_jid", Mode::ForShare),
        decl("outbox", Mode::Update),
    ];
    let unknown = [
        decl("outbox", Mode::ForUpdate),
        decl("dest_jid", Mode::ForShare),
        decl("outbox", Mode::Update),
        decl("outbox", Mode::Update),
    ];
    check_path(&order, &claim).unwrap();
    check_path(&order, &unknown).unwrap();
    // Without the earlier outbox lock the same UPDATE is a new lock out of order.
    let unlocked = [
        decl("dest_jid", Mode::ForShare),
        decl("outbox", Mode::Update),
    ];
    assert!(check_path(&order, &unlocked).is_err());
    // An INSERT is a new row, never a re-touch.
    let insert = [
        decl("outbox", Mode::ForUpdate),
        decl("dest_jid", Mode::ForShare),
        decl("outbox", Mode::Insert),
    ];
    assert!(check_path(&order, &insert).is_err());
}

// txn.md §5 retry worker: ask FOR UPDATE first, then outbox.
#[test]
fn invoice_lock_lint_retry_worker_declared() {
    let path = [
        decl("ask", Mode::ForUpdate),
        decl("outbox", Mode::Update),
        decl("outbox", Mode::Insert),
    ];
    check_path(&lock_order(), &path).unwrap();
}

#[test]
fn invoice_lock_lint_confirm_lock_orders_by_id() {
    assert_eq!(
        classify(sql::INVOICE_LOCK_PAIR).unwrap(),
        Some(("invoice".to_owned(), Mode::ForUpdate))
    );
    assert!(sql::INVOICE_LOCK_PAIR.contains("ORDER BY id"));
    for plan in [CONFIRM_UI_PLAN, CONFIRM_WA_PLAN] {
        let locks = plan
            .prefix
            .iter()
            .filter(|s| classify(s).unwrap() == Some(("invoice".to_owned(), Mode::ForUpdate)))
            .count();
        assert_eq!(locks, 1, "{}: both rows in one statement", plan.name);
    }
}

#[test]
fn invoice_lock_lint_token_check_between_locks_and_cas() {
    for plan in [CONFIRM_UI_PLAN, CONFIRM_WA_PLAN] {
        for (arm, path) in plan.paths() {
            let at = |s: &str| path.iter().position(|p| *p == s).unwrap();
            let token = at(sql::BIND_PROMPT_SHARE);
            let lock = at(sql::INVOICE_LOCK_PAIR);
            let first_update = path
                .iter()
                .position(|s| classify(s).unwrap() == Some(("invoice".to_owned(), Mode::Update)))
                .unwrap();
            assert!(lock < token, "{} {arm}: token after the locks", plan.name);
            assert!(
                token < first_update,
                "{} {arm}: token before any CAS",
                plan.name
            );
            // Old CURRENT -> SUPERSEDED comes before new RECEIVED -> CURRENT.
            assert!(at(sql::INVOICE_SUPERSEDE_OLD_CAS) < at(sql::INVOICE_CURRENT_NEW_CAS));
        }
    }
}

#[test]
fn invoice_lock_lint_slot_positions() {
    let order = lock_order();
    let at = |t: &str| slot(&order, t).unwrap();
    assert!(at("invoice") < at("invoice_bind_prompt"));
    assert!(at("invoice_bind_prompt") < at("series"));
    assert!(at("note_number") < at("invoice_adjust"));
    assert!(at("ask") < at("banner"));
    assert_eq!(at("dest_jid"), at("setting"));
}

#[test]
fn invoice_lock_lint_plans_are_sql_only() {
    for plan in PLANS {
        for (arm, path) in plan.paths() {
            for s in path {
                classify(s).unwrap_or_else(|e| panic!("{} {arm}: {e}", plan.name));
                let lower = s.to_ascii_lowercase();
                for io in ["http", "gowa", "send(", "fetch(", "curl"] {
                    assert!(!lower.contains(io), "{} {arm}: network step {s}", plan.name);
                }
            }
        }
    }
    assert!(classify("DELETE FROM invoice WHERE id = $1").is_err());
    assert!(classify("gowa.send(msg)").is_err());
}

#[test]
fn invoice_lock_lint_unknown_table_fails() {
    let order = lock_order();
    let err = check_path(&order, &[decl("not_a_table", Mode::Insert)]).unwrap_err();
    assert!(err.contains("not_a_table"), "{err}");
}

#[test]
fn invoice_lock_lint_negative_adjust_before_note() {
    let order = lock_order();
    let bad = parse_path(&[
        "INSERT INTO invoice_adjust (old_invoice_id) VALUES ($1)",
        "SELECT id FROM note WHERE id = $1 FOR UPDATE",
    ])
    .unwrap();
    let err = check_path(&order, &bad).unwrap_err();
    assert!(err.contains("note"), "{err}");
}

#[test]
fn invoice_lock_lint_negative_joined_arms() {
    const FIXTURE: TxnPlan = TxnPlan {
        name: "fixture",
        prefix: &["SELECT id FROM invoice WHERE id = $1 FOR UPDATE"],
        arms: &[
            Arm {
                name: "a",
                steps: &["INSERT INTO outbox (kind) VALUES ('wa_reply')"],
            },
            Arm {
                name: "b",
                steps: &["SELECT id FROM note WHERE id = $1 FOR UPDATE"],
            },
        ],
        suffix: &["SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE"],
    };
    let order = lock_order();
    // Linearized correctly, every path passes.
    lint_plan(&order, &FIXTURE).unwrap();
    // Joined (prefix + a + b + suffix), note comes after outbox and fails.
    let joined: Vec<&str> = FIXTURE
        .prefix
        .iter()
        .chain(FIXTURE.arms[0].steps)
        .chain(FIXTURE.arms[1].steps)
        .chain(FIXTURE.suffix)
        .copied()
        .collect();
    assert!(check_path(&order, &parse_path(&joined).unwrap()).is_err());
}

#[test]
fn invoice_lock_lint_confirm_cas_needs_the_pair_lock() {
    // The CAS after the token check is a re-touch of the locked rows; without the pair lock it is
    // a new invoice lock after `invoice_bind_prompt` and fails.
    let order = lock_order();
    let path: Vec<&str> = CONFIRM_UI_PLAN
        .path("sheet_not_posted")
        .unwrap()
        .into_iter()
        .filter(|s| *s != sql::INVOICE_LOCK_PAIR)
        .collect();
    let err = check_path(&order, &parse_path(&path).unwrap()).unwrap_err();
    assert!(err.contains("invoice_bind_prompt"), "{err}");
}

// CR-104: the DO revision read is unlocked (no slot), between the token check and CAS 1.
#[test]
fn invoice_lock_lint_confirm_do_rev_read_unlocked() {
    assert_eq!(classify(sql::DO_CURRENT_REV), Ok(None));
    let order = lock_order();
    for plan in [CONFIRM_UI_PLAN, CONFIRM_WA_PLAN] {
        for (arm, path) in plan.paths() {
            let at = |s: &str| path.iter().position(|p| *p == s);
            let rev = at(sql::DO_CURRENT_REV).unwrap_or_else(|| panic!("{} {arm}", plan.name));
            assert!(
                at(sql::BIND_PROMPT_SHARE).unwrap() < rev,
                "{} {arm}",
                plan.name
            );
            assert!(
                rev < at(sql::INVOICE_SUPERSEDE_OLD_CAS).unwrap(),
                "{} {arm}",
                plan.name
            );
        }
        lint_plan(&order, &plan).unwrap();
    }
}

// CR-064 net line (LLD txn2 B2): the CURRENT row of the chain FOR UPDATE, then the line INSERT at
// the `invoice` slot (R-6 iii).
#[test]
fn invoice_lock_lint_net_line() {
    let order = lock_order();
    assert!(PLANS.iter().any(|p| p.name == "net_line"));
    assert!(PLANS.contains(&NET_LINE_PLAN));
    for plan in PLANS {
        lint_plan(&order, plan).unwrap_or_else(|e| panic!("{e}"));
    }
    assert_eq!(NET_LINE_PLAN.arms.len(), 1);
    let (_, path) = &NET_LINE_PLAN.paths()[0];
    assert_eq!(
        path,
        &vec![sql::INVOICE_LOCK_CURRENT_BY_ROOT, sql::INVOICE_LINE_INSERT]
    );
    assert_eq!(
        locked_tables(&NET_LINE_PLAN, NET_LINE_PLAN.arms[0].name),
        [
            ("invoice".to_owned(), Mode::ForUpdate),
            ("invoice_line".to_owned(), Mode::Insert),
        ]
    );
    assert_eq!(
        slot(&order, "invoice_line").unwrap(),
        slot(&order, "invoice").unwrap()
    );
}

#[test]
fn invoice_lock_lint_negative_net_line_after_series() {
    let order = lock_order();
    let bad = parse_path(&[
        sql::INVOICE_LOCK_CURRENT_BY_ROOT,
        "SELECT id FROM series WHERE id = $1 FOR UPDATE",
        sql::INVOICE_LINE_INSERT,
    ])
    .unwrap();
    let err = check_path(&order, &bad).unwrap_err();
    assert!(err.contains("invoice_line"), "{err}");
}
