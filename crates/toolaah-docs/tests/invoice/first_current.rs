//! First-CURRENT (txn.md §2; api.md §1 `POST /v1/invoices/{id}/current`).

use toolaah_docs::invoice::{
    FIRST_CURRENT_PLAN, FirstCurrent, InvoiceError, InvoiceStatus, LksNotice, StoreError,
    first_current, sql,
};

use crate::lint::Mode;
use crate::support::{FakeStore, Inv, block_on, expected, step, stub_tx};

fn run(store: &FakeStore, id: i64, version: i32) -> Result<FirstCurrent, InvoiceError> {
    let (mut tx, _) = stub_tx();
    block_on(first_current(store, &mut tx, id, version, "ui:clerk/dev-1"))
}

#[test]
fn invoice_first_current_success() {
    let store = FakeStore::seeded(&[Inv::received(83, "83")]);
    let out = run(&store, 83, 1).unwrap();
    assert_eq!(
        out,
        FirstCurrent {
            id: 83,
            status: InvoiceStatus::Current,
            chain_root_id: 83,
        }
    );
    let row = store.inv(83);
    assert_eq!(row.status, InvoiceStatus::Current);
    assert!(row.is_current);
    assert_eq!(row.chain_root_id, Some(83));
    assert_eq!(row.version, 2);
    let log = store.log();
    assert_eq!(
        log,
        expected(&FIRST_CURRENT_PLAN, "savepoint_success", true)
    );
    assert_eq!(
        log,
        [
            step("trade", Mode::ForShare),
            step("invoice", Mode::ForUpdate),
            step("first_current", Mode::Savepoint),
            step("invoice", Mode::Update),
            step("ledger_head", Mode::ForUpdate),
        ]
    );
    let sp = log.iter().position(|(_, m)| *m == Mode::Savepoint).unwrap();
    let up = log.iter().position(|(_, m)| *m == Mode::Update).unwrap();
    assert!(sp < up, "Savepoint before the invoice Update");
    assert_eq!(store.events()[0].action, "invoice.current");
}

#[test]
fn invoice_first_current_unlinked_skips_trade() {
    let mut inv = Inv::received(90, "90");
    inv.booking_id = None;
    inv.do_id = Some(5);
    let store = FakeStore::seeded(&[inv]);
    run(&store, 90, 1).unwrap();
    assert_eq!(
        store.log(),
        expected(&FIRST_CURRENT_PLAN, "savepoint_success", false)
    );
}

#[test]
fn invoice_first_current_unique_rolls_back_and_prompts() {
    // 82 is already CURRENT on the same party and booking: 83's CAS hits the live-key index.
    let store = FakeStore::seeded(&[Inv::current(82, "82"), Inv::received(83, "83")]);
    let err = run(&store, 83, 1).unwrap_err();
    assert_eq!((err.code(), err.name()), (2019, "INVOICE_STATE"));
    let row = store.inv(83);
    assert_eq!(row.status, InvoiceStatus::Received);
    assert!(!row.is_current);
    assert_eq!(row.version, 1);
    let log = store.log();
    assert_eq!(log, expected(&FIRST_CURRENT_PLAN, "unique_rollback", true));
    let rb = log
        .iter()
        .position(|(_, m)| *m == Mode::RollbackTo)
        .unwrap();
    assert_eq!(log[rb + 1], step("outbox", Mode::Insert));
    // The lock is kept: no second invoice lock after the rollback.
    let locks = log
        .iter()
        .filter(|(t, m)| t == "invoice" && *m == Mode::ForUpdate)
        .count();
    assert_eq!(locks, 1);
    assert_eq!(
        store.outbox()[0].notice,
        Some(LksNotice::BindNeeded { invoice_id: 83 })
    );
    // No auto-bind: 82 is untouched and nothing links the two.
    assert_eq!(store.inv(82), Inv::current(82, "82"));
    assert!(store.state().prompts.is_empty());
    assert!(store.events().is_empty());
}

#[test]
fn invoice_first_current_forced_23505_is_2019() {
    let store = FakeStore {
        fail_first_cas: Some(StoreError::Unique),
        ..FakeStore::seeded(&[Inv::received(83, "83")])
    };
    let err = run(&store, 83, 1).unwrap_err();
    assert_eq!(err.code(), 2019);
    assert_eq!(store.inv(83).status, InvoiceStatus::Received);
    assert_eq!(
        store.log(),
        expected(&FIRST_CURRENT_PLAN, "unique_rollback", true)
    );
}

#[test]
fn invoice_first_current_check_is_2020() {
    // Neither booking nor DO.
    let mut neither = Inv::received(83, "83");
    neither.booking_id = None;
    let store = FakeStore::seeded(&[neither]);
    let err = run(&store, 83, 1).unwrap_err();
    assert_eq!(
        (err.code(), err.name(), err.http()),
        (2020, "INVOICE_CHECK", Some(400))
    );
    assert_eq!(store.inv(83).status, InvoiceStatus::Received);
    assert!(store.outbox().is_empty());
    // Null party.
    let mut no_party = Inv::received(84, "84");
    no_party.party_id = None;
    let store = FakeStore::seeded(&[no_party]);
    assert_eq!(run(&store, 84, 1).unwrap_err().code(), 2020);
    // T1 transition trigger.
    let store = FakeStore {
        fail_first_cas: Some(StoreError::Raise {
            rule: "inv_transition".to_owned(),
        }),
        ..FakeStore::seeded(&[Inv::received(85, "85")])
    };
    assert_eq!(run(&store, 85, 1).unwrap_err().code(), 2020);
}

#[test]
fn invoice_first_current_zero_row_cas_is_2019() {
    let store = FakeStore::seeded(&[Inv::received(83, "83")]);
    let err = run(&store, 83, 9).unwrap_err();
    assert_eq!(err.code(), 2019);
    assert_eq!(store.inv(83).status, InvoiceStatus::Received);
    assert!(store.outbox().is_empty());
    assert!(!store.log().iter().any(|(t, _)| t == "ledger_head"));
}

#[test]
fn invoice_first_current_not_received_is_2019() {
    let store = FakeStore::seeded(&[Inv::current(83, "83")]);
    assert_eq!(run(&store, 83, 2).unwrap_err().code(), 2019);
    assert_eq!(store.writes(), 0);
}

// CR-064 R-6: both RECEIVED -> CURRENT CAS statements are the issue statement; the supersede CAS
// never touches `issued_at`.
#[test]
fn invoice_issue_cas_stamps_issued_at() {
    for cas in [sql::INVOICE_FIRST_CURRENT_CAS, sql::INVOICE_CURRENT_NEW_CAS] {
        assert_eq!(
            cas.matches("issued_at = clock_timestamp()").count(),
            1,
            "{cas}"
        );
        assert!(cas.contains("issued_at IS NULL"), "{cas}");
        assert!(
            cas.contains("status = 'CURRENT', is_current = true"),
            "{cas}"
        );
        assert!(cas.contains("status = 'RECEIVED' AND version = $"), "{cas}");
        assert!(cas.starts_with("UPDATE invoice SET "), "{cas}");
        assert_eq!(cas.matches(';').count(), 0, "one statement: {cas}");
    }
    assert!(sql::INVOICE_FIRST_CURRENT_CAS.contains("chain_root_id = id"));
    assert!(sql::INVOICE_FIRST_CURRENT_CAS.contains("WHERE id = $1"));
    assert!(sql::INVOICE_CURRENT_NEW_CAS.contains("supersedes_id = $2, chain_root_id = $3"));
    assert!(sql::INVOICE_CURRENT_NEW_CAS.contains("version = $4"));
    assert!(!sql::INVOICE_SUPERSEDE_OLD_CAS.contains("issued_at"));
}

#[test]
fn invoice_issue_first_current_stamps_issued_at() {
    let store = FakeStore::seeded(&[Inv::received(83, "83")]);
    assert_eq!(store.inv(83).issued_at, None);
    run(&store, 83, 1).unwrap();
    let row = store.inv(83);
    assert_eq!(row.status, InvoiceStatus::Current);
    assert!(row.issued_at.is_some());
    // The row lock comes before the issue CAS.
    let log = store.state().sql.clone();
    let lock = log
        .iter()
        .position(|s| *s == sql::INVOICE_LOCK_RECEIVED)
        .unwrap();
    let cas = log
        .iter()
        .position(|s| *s == sql::INVOICE_FIRST_CURRENT_CAS)
        .unwrap();
    assert!(lock < cas);
}

#[test]
fn invoice_issue_first_current_already_issued_is_2019() {
    let mut inv = Inv::received(83, "83");
    inv.issued_at = Some(7);
    let store = FakeStore::seeded(&[inv.clone()]);
    let err = run(&store, 83, 1).unwrap_err();
    assert_eq!((err.code(), err.name()), (2019, "INVOICE_STATE"));
    assert_eq!(store.inv(83), inv, "row unchanged");
    assert!(store.events().is_empty());
}
