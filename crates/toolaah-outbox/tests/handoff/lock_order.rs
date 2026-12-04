//! F8 N1/N2 lock order: the handoff's own lock log, the fixtures that must fail and the real tree
//! that must pass (04-lld/06-delta-v032-txn.md §1; contracts/sql/0020_outbox_holding_lock.sql;
//! contracts/sql/lock_order.txt).

use std::fs;

use toolaah_outbox::handoff::{GateState, HandoffOutcome, LockMode};

use crate::lint::{F8, Lock, check, check_file, manifest_dir, rel, root, slot, sources};
use crate::{DM, pid, rig, wa_row};

#[tokio::test]
async fn n1_msg_claim_before_outbox() {
    let r = rig();
    r.store.set_gate(GateState::Open, 2);
    r.store.set_number_parties(DM, &[pid(7), pid(3)]);
    r.store.set_switch(pid(3), true);
    r.store.set_switch(pid(7), true);
    let mut row = wa_row(1, DM, None);
    row.claim_key = Some("wa:msg-1".to_string());
    r.store.seed_row(row);
    assert!(matches!(r.run(1).await, HandoffOutcome::Handed(_)));

    let log = r.store.lock_log();
    let got: Vec<(&str, LockMode, &str)> = log
        .iter()
        .map(|e| (e.table, e.mode, e.row.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("outbox", LockMode::Read, "1"),
            ("msg_claim", LockMode::Share, "wa:msg-1"),
            ("outbox", LockMode::UpdateSkipLocked, "1"),
            ("party_send_switch", LockMode::Share, "3"),
            ("party_send_switch", LockMode::Share, "7"),
            ("setting", LockMode::Share, "outbound_gate"),
        ]
    );

    // The same checker as the source lint passes, and the locks never go back in F8.
    let locks: Vec<Lock> = log
        .iter()
        .filter(|e| e.mode != LockMode::Read)
        .map(|e| Lock {
            table: e.table.to_string(),
            share: e.mode == LockMode::Share,
            ordered_by_party: true,
            at: format!("lock log {}", e.row),
        })
        .collect();
    assert_eq!(check(&locks), Vec::<String>::new());
    let slots: Vec<usize> = locks.iter().map(|l| slot(&l.table).unwrap()).collect();
    assert!(slots.is_sorted(), "{slots:?}");
    let ids: Vec<i64> = log
        .iter()
        .filter(|e| e.table == "party_send_switch")
        .map(|e| e.row.parse().unwrap())
        .collect();
    assert!(ids.is_sorted(), "{ids:?}");
}

#[test]
fn n1_outbox_then_claim_lint_fails() {
    let path = manifest_dir().join("tests/handoff/fixtures/n1_outbox_then_claim.sql");
    let got = check_file(&path, "n1 fixture");
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].starts_with("N1: msg_claim"), "{got:?}");
}

#[test]
fn n2_party_before_trade_lint_fails() {
    let path = manifest_dir().join("tests/handoff/fixtures/n2_party_then_trade.sql");
    let got = check_file(&path, "n2 fixture");
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].starts_with("N2: trade"), "{got:?}");
}

#[test]
fn lock_order_lint_real_tree_passes() {
    let root = root();
    let files = sources(&root);
    assert!(
        files
            .iter()
            .any(|p| rel(&root, p) == "contracts/sql/0020_outbox_holding_lock.sql"),
        "scan did not reach contracts/sql"
    );
    let mut bad = Vec::new();
    for path in &files {
        bad.extend(check_file(path, &rel(&root, path)));
    }
    assert!(bad.is_empty(), "lock-order violations:\n{}", bad.join("\n"));
}

#[test]
fn f8_matches_lock_order_txt() {
    let text = fs::read_to_string(root().join("contracts/sql/lock_order.txt")).unwrap();
    let mut last = None;
    for table in text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let pos = slot(table).unwrap_or_else(|| panic!("{table} missing from F8 {F8:?}"));
        assert!(last < Some(pos), "{table} out of order against F8");
        last = Some(pos);
    }
    assert!(last.is_some(), "lock_order.txt is empty");
}

#[test]
fn checker_rules() {
    let lock = |table: &str, share: bool, ordered: bool| Lock {
        table: table.to_string(),
        share,
        ordered_by_party: ordered,
        at: "t".to_string(),
    };
    // N1: setting after outbox is fine; trade after outbox is not.
    assert!(check(&[lock("outbox", false, false), lock("setting", true, false)]).is_empty());
    assert_eq!(
        check(&[lock("outbox", false, false), lock("trade", false, false)]).len(),
        1
    );
    // N2: ask after party is not fine; unordered switch share is not fine.
    assert_eq!(
        check(&[lock("party", false, false), lock("ask", false, false)]).len(),
        1
    );
    assert_eq!(check(&[lock("party_send_switch", true, false)]).len(), 1);
    assert!(
        check(&[
            lock("trade", false, false),
            lock("party_send_switch", true, true)
        ])
        .is_empty()
    );
    // Tables outside F8 are ignored.
    assert!(check(&[lock("outbox", false, false), lock("pg_class", true, false)]).is_empty());
}
