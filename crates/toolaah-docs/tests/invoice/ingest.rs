//! Ingest RECEIVED (txn.md §1; api.md §1 `POST /v1/invoices`).

use std::sync::atomic::Ordering;

use toolaah_docs::invoice::{
    INGEST_PLAN, IngestRequest, InvoiceError, InvoiceStatus, fy_label, ingest,
};
use toolaah_ports::IstDate;

use crate::lint::Mode;
use crate::support::{FakeStore, FixedClock, block_on, date, expected, step, stub_tx};

fn req(no: &str, booking: Option<i64>) -> IngestRequest {
    IngestRequest {
        issuer_id: 1,
        invoice_no: no.to_owned(),
        fy: None,
        document_date: None,
        party_id: Some(7),
        booking_id: booking,
        do_id: None,
        payload: "{}".to_owned(),
        actor: "ui:clerk/dev-1".to_owned(),
    }
}

fn run(store: &FakeStore, today: IstDate, r: &IngestRequest) -> Result<i64, InvoiceError> {
    let (mut tx, committed) = stub_tx();
    let out = block_on(ingest(store, &FixedClock(today), &mut tx, r));
    assert!(!committed.load(Ordering::SeqCst), "ingest must not commit");
    out.map(|i| {
        assert_eq!(i.status, InvoiceStatus::Received);
        i.id
    })
}

#[test]
fn invoice_ingest_received_with_booking() {
    let store = FakeStore::default();
    let id = run(&store, date(2026, 12, 5), &req("83", Some(41))).unwrap();
    let row = store.inv(id);
    assert_eq!(row.status, InvoiceStatus::Received);
    assert!(!row.is_current);
    assert_eq!(row.version, 1);
    assert_eq!(row.chain_root_id, None);
    assert_eq!(
        store.log(),
        [
            step("trade", Mode::ForShare),
            step("invoice", Mode::Insert),
            step("invoice_bar", Mode::Insert),
            step("ledger_head", Mode::ForUpdate),
        ]
    );
    assert_eq!(store.log(), expected(&INGEST_PLAN, "with_booking", true));
    assert_eq!(store.state().locked_trades, [41]);
    assert_eq!(store.events()[0].action, "invoice.received");
    // Ingest writes no outbox row and no CAS.
    assert!(store.outbox().is_empty());
}

#[test]
fn invoice_ingest_received_without_booking() {
    let store = FakeStore::default();
    run(&store, date(2026, 12, 5), &req("83", None)).unwrap();
    assert_eq!(
        store.log(),
        [
            step("invoice", Mode::Insert),
            step("invoice_bar", Mode::Insert),
            step("ledger_head", Mode::ForUpdate)
        ]
    );
    assert_eq!(store.log(), expected(&INGEST_PLAN, "without_booking", true));
}

#[test]
fn invoice_ingest_fy_boundaries() {
    assert_eq!(fy_label(date(2027, 3, 31)).unwrap(), "2026-27");
    assert_eq!(fy_label(date(2027, 4, 1)).unwrap(), "2027-28");
    assert_eq!(fy_label(date(2099, 4, 1)).unwrap(), "2099-00");
    assert_eq!(fy_label(date(2000, 1, 15)).unwrap(), "1999-00");
}

#[test]
fn invoice_ingest_fy_from_document_date_else_clock() {
    let store = FakeStore::default();
    // document_date wins over the Clock.
    let mut r = req("A1", None);
    r.document_date = Some(date(2027, 3, 31));
    let a = run(&store, date(2027, 4, 1), &r).unwrap();
    assert_eq!(store.inv(a).fy, "2026-27");
    let mut r = req("A2", None);
    r.document_date = Some(date(2027, 4, 1));
    let b = run(&store, date(2027, 3, 31), &r).unwrap();
    assert_eq!(store.inv(b).fy, "2027-28");
    // No document_date: the Clock's IST date.
    let c = run(&store, date(2027, 3, 31), &req("A3", None)).unwrap();
    assert_eq!(store.inv(c).fy, "2026-27");
    let d = run(&store, date(2027, 4, 1), &req("A4", None)).unwrap();
    assert_eq!(store.inv(d).fy, "2027-28");
    // A given fy is used as is.
    let mut r = req("A5", None);
    r.fy = Some("2025-26".to_owned());
    let e = run(&store, date(2027, 4, 1), &r).unwrap();
    assert_eq!(store.inv(e).fy, "2025-26");
}

#[test]
fn invoice_ingest_unique_clash_is_2019() {
    let store = FakeStore::default();
    run(&store, date(2026, 12, 5), &req("83", Some(41))).unwrap();
    let before = store.log().len();
    let err = run(&store, date(2026, 12, 5), &req("83", Some(41))).unwrap_err();
    assert_eq!(err.code(), 2019);
    assert_eq!(err.name(), "INVOICE_STATE");
    assert_eq!(err.http(), Some(409));
    // No invoice UPDATE and no ledger step after the failed INSERT.
    let tail = store.log()[before..].to_vec();
    assert_eq!(
        tail,
        [step("trade", Mode::ForShare), step("invoice", Mode::Insert)]
    );
    assert!(!store.log().iter().any(|(_, m)| *m == Mode::Update));
}
