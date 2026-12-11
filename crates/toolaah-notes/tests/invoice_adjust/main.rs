//! U2.52 M38 DN adjust step tests (FR-153, FR-154; 04-lld/09-delta-v048-txn.md §3,
//! 09-delta-v048-data.md T4/T5/T5b, 09-delta-v048-api.md §3). Every test name starts with
//! `invoice_adjust_`.
// `toolaah_ports::Error` is >= 256 bytes by contract (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use toolaah_notes::invoice_adjust::{
    ADJUST_STEPS, AdjustError, AdjustRequest, AdjustStoreError, Adjusted, adjust, delta_paise,
    existing,
};
use toolaah_ports::{Error, ErrorCode};

use support::{FakeStore, Mode, Note, block_on, dn, stub_tx};

fn req(old: i64, new: i64, old_net: i64, new_net: i64) -> AdjustRequest {
    AdjustRequest {
        old_invoice_id: old,
        new_invoice_id: new,
        old_net_paise: old_net,
        new_net_paise: new_net,
        actor: "ui:clerk/dev-1".to_owned(),
    }
}

fn run(store: &FakeStore, r: &AdjustRequest) -> Result<Adjusted, AdjustError> {
    let (mut tx, committed) = stub_tx();
    let out = block_on(adjust(store, &mut tx, r));
    assert!(
        !committed.load(Ordering::SeqCst),
        "the step must not commit"
    );
    out
}

/// DNs 1, 2 ref invoice 82; DN 3 is on the same booking with another ref; CN 4 and the
/// CANCELLED DN 5 ref 82 but are not ISSUED DNs.
fn seeded() -> FakeStore {
    let mut cn = dn(4, 41, 82);
    cn.kind = "CN";
    let mut cancelled = dn(5, 41, 82);
    cancelled.status = "CANCELLED";
    FakeStore::seeded(vec![
        dn(2, 41, 82),
        dn(1, 41, 82),
        dn(3, 41, 99),
        cn,
        cancelled,
    ])
}

#[test]
fn invoice_adjust_dn_pointer_only_stored_ref() {
    let store = seeded();
    let before: Vec<Note> = store.state().notes.clone();
    let out = run(&store, &req(82, 83, 15_345_200, 15_341_488)).unwrap();
    assert_eq!(out.adjusted_note_ids, [1, 2]);
    for id in [1, 2] {
        let n = store.note(id);
        assert_eq!((n.status, n.adjusted_in_invoice_id), ("ADJUSTED", Some(83)));
    }
    // Same booking, other ref; CN; CANCELLED: untouched.
    for id in [3, 4, 5] {
        let was = before.iter().find(|n| n.id == id).unwrap();
        assert_eq!(&store.note(id), was);
    }
}

#[test]
fn invoice_adjust_dn_pointer_kept_on_later_supersede() {
    let store = seeded();
    run(&store, &req(82, 83, 100, 90)).unwrap();
    // A DN raised against 83 after the first supersede.
    store.state().notes.push(dn(6, 41, 83));
    let out = run(&store, &req(83, 84, 90, 80)).unwrap();
    assert_eq!(out.adjusted_note_ids, [6]);
    assert_eq!(store.note(6).adjusted_in_invoice_id, Some(84));
    // DNs adjusted in 83 keep their pointer to 83.
    for id in [1, 2] {
        let n = store.note(id);
        assert_eq!((n.status, n.adjusted_in_invoice_id), ("ADJUSTED", Some(83)));
        assert_eq!(n.version, 2, "DN {id} written once");
    }
}

#[test]
fn invoice_adjust_delta_golden() {
    assert_eq!(delta_paise(15_345_200, 15_341_488).unwrap(), -3712);
    assert_eq!(delta_paise(100, 250).unwrap(), 150);
    let store = seeded();
    let out = run(&store, &req(82, 83, 15_345_200, 15_341_488)).unwrap();
    assert_eq!(out.delta_paise, -3712);
    assert_eq!(out.adjust_id, 500);
    assert_eq!(store.state().adjusts[0].3, -3712);
}

#[test]
fn invoice_adjust_delta_replay_returns_first_row() {
    let store = seeded();
    let first = run(&store, &req(82, 83, 15_345_200, 15_341_488)).unwrap();
    let writes = store.writes();
    let log = store.log().len();
    // A different net on the replay changes nothing: the first row wins.
    let again = run(&store, &req(82, 83, 1, 2)).unwrap();
    assert_eq!(
        (again.adjust_id, again.delta_paise),
        (first.adjust_id, -3712)
    );
    assert!(again.adjusted_note_ids.is_empty());
    assert_eq!(store.writes(), writes);
    assert_eq!(
        store.log().len(),
        log,
        "replay takes no lock and writes nothing"
    );
    assert_eq!(store.state().adjusts.len(), 1);
    let (mut tx, _) = stub_tx();
    let row = block_on(existing(&store, &mut tx, 82, 83))
        .unwrap()
        .unwrap();
    assert_eq!((row.id, row.delta_paise), (500, -3712));
}

#[test]
fn invoice_adjust_delta_overflow_zero_writes() {
    let store = seeded();
    let err = run(&store, &req(82, 83, i64::MIN, i64::MAX)).unwrap_err();
    assert_eq!((err.code(), err.name()), (2020, "INVOICE_CHECK"));
    let err = run(&store, &req(82, 83, 1, i64::MIN)).unwrap_err();
    assert_eq!(err.code(), 2020);
    assert!(store.log().is_empty());
    assert_eq!(store.note(1).status, "ISSUED");
    assert!(store.state().adjusts.is_empty());
    assert!(delta_paise(i64::MAX, i64::MIN).is_err());
    assert_eq!(delta_paise(0, i64::MAX).unwrap(), i64::MAX);
}

#[test]
fn invoice_adjust_lock_order() {
    let store = seeded();
    run(&store, &req(82, 83, 10, 20)).unwrap();
    assert_eq!(
        store.log(),
        [
            ("note", Mode::ForUpdate),
            ("note", Mode::Update),
            ("invoice_adjust", Mode::Insert),
        ]
    );
    // No DN to adjust: no note update, still one adjust row.
    let store = FakeStore::seeded(vec![dn(3, 41, 99)]);
    run(&store, &req(82, 83, 10, 20)).unwrap();
    assert_eq!(
        store.log(),
        [("note", Mode::ForUpdate), ("invoice_adjust", Mode::Insert)]
    );
    assert!(!store.log().iter().any(|(t, _)| *t == "note_number"));
}

#[test]
fn invoice_adjust_posted_untouched() {
    let store = seeded();
    let amounts: Vec<(i64, i64)> = store
        .state()
        .notes
        .iter()
        .map(|n| (n.id, n.amount_rupee))
        .collect();
    run(&store, &req(82, 83, 15_345_200, 15_341_488)).unwrap();
    run(&store, &req(82, 83, 15_345_200, 15_341_488)).unwrap();
    for (id, amount) in amounts {
        assert_eq!(store.note(id).amount_rupee, amount, "note {id} amount");
    }
    for (table, mode) in store.log() {
        if matches!(mode, Mode::Update) {
            assert_eq!(table, "note");
        }
        assert!(
            !["settlement", "event", "ledger_head", "sheet"].contains(&table),
            "{table} touched"
        );
    }
    // The only note write sets status and the pointer; invoice_adjust is only inserted.
    let [_, _, note_update, insert] = ADJUST_STEPS;
    for col in ["amount_rupee", "qty", "paise"] {
        assert!(!note_update.contains(col), "note update writes {col}");
    }
    assert!(note_update.contains("adjusted_in_invoice_id IS NULL"));
    assert!(insert.starts_with("INSERT INTO invoice_adjust"));
    for s in ADJUST_STEPS {
        assert!(!s.starts_with("DELETE"));
        assert!(!s.starts_with("UPDATE invoice"));
    }
}

#[test]
fn invoice_adjust_sql_matches_confirm_plan_copy() {
    // toolaah-docs lists these statements in its confirm plan for the lock lint; the copies must
    // be byte-for-byte the ones run here.
    let dir = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let path = dir.join("../toolaah-docs/src/invoice/sql.rs");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    for s in ADJUST_STEPS {
        assert!(
            text.contains(&format!("{s:?}")),
            "toolaah-docs sql.rs lacks {s}"
        );
    }
}

#[test]
fn invoice_adjust_error_mapping() {
    let map = AdjustError::from_store;
    assert_eq!(
        (
            map(AdjustStoreError::Unique).code(),
            map(AdjustStoreError::Unique).name()
        ),
        (2019, "INVOICE_STATE")
    );
    assert_eq!(map(AdjustStoreError::Check).code(), 2020);
    assert_eq!(map(AdjustStoreError::Check).http(), Some(400));
    let t1 = map(AdjustStoreError::Raise {
        rule: "inv_transition".to_owned(),
    });
    assert_eq!(t1.code(), 2020);
    for rule in ["adjust_append", "note_adjusted", "note_adj_ref"] {
        let e = map(AdjustStoreError::Raise {
            rule: rule.to_owned(),
        });
        assert_eq!(
            (e.code(), e.name(), e.http()),
            (2024, "INVOICE_QUERY_GUARD_TRIPPED", Some(409))
        );
    }
    let busy = Error::new(ErrorCode::Busy, "lock_timeout");
    assert_eq!(
        map(AdjustStoreError::Port(busy.clone())),
        AdjustError::Port(busy)
    );
}
