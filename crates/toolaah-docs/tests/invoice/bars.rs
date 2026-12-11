//! CR-082 `invoice_bar` at ingest, the 2020 mappings, and `do_id` on supersede (ADR-024 amended
//! 07-12 06:45; 0221).

use std::sync::atomic::Ordering;

use toolaah_docs::invoice::{
    INGEST_PLAN, INVOICE_BAR_CAP_RULE, IngestRequest, InvoiceError, InvoiceStatus, StoreError,
    ingest, sql,
};

use crate::confirm::{TOKEN, run as confirm, seeded, ui};
use crate::support::{FakeStore, FixedClock, block_on, date, stub_tx};

fn req(no: &str, payload: &str) -> IngestRequest {
    IngestRequest {
        issuer_id: 1,
        invoice_no: no.to_owned(),
        fy: None,
        document_date: None,
        party_id: Some(7),
        booking_id: Some(41),
        do_id: None,
        payload: payload.to_owned(),
        actor: "ui:clerk/dev-1".to_owned(),
    }
}

fn run(store: &FakeStore, r: &IngestRequest) -> Result<i64, InvoiceError> {
    let (mut tx, committed) = stub_tx();
    let out = block_on(ingest(store, &FixedClock(date(2026, 12, 5)), &mut tx, r));
    assert!(!committed.load(Ordering::SeqCst), "ingest must not commit");
    out.map(|i| i.id)
}

fn bars(list: &[(&str, &str)]) -> String {
    let items: Vec<String> = list
        .iter()
        .map(|(no, w)| format!("{{\"bar_no\":\"{no}\",\"weight\":\"{w}\"}}"))
        .collect();
    format!("{{\"net_paise\":0,\"bars\":[{}]}}", items.join(","))
}

#[test]
fn invoice_cr082_ingest_bars_between_insert_and_ledger_head() {
    let store = FakeStore::default();
    let id = run(
        &store,
        &req("83", &bars(&[("B1", "10000"), ("B2", "20000")])),
    )
    .unwrap();
    let st = store.state().sql.clone();
    assert_eq!(
        st,
        [
            sql::TRADE_SHARE,
            sql::INVOICE_INSERT,
            sql::INVOICE_BAR_INSERT,
            sql::LEDGER_HEAD
        ]
    );
    assert_eq!(INGEST_PLAN.path("with_booking").unwrap(), st);
    assert_eq!(
        store.bars(),
        [
            (id, "B1".to_owned(), "10000".to_owned()),
            (id, "B2".to_owned(), "20000".to_owned())
        ]
    );
    assert_eq!(store.events().len(), 1);
}

#[test]
fn invoice_cr082_bar_insert_sql_is_one_multi_row_cast() {
    let s = sql::INVOICE_BAR_INSERT;
    assert!(s.starts_with("INSERT INTO invoice_bar (invoice_id, bar_no, weight_e4) SELECT $1,"));
    assert!(s.contains("(b->>'weight')::bigint"));
    assert!(s.contains("jsonb_array_elements(COALESCE($2::jsonb -> 'bars', '[]'::jsonb))"));
    assert!(!s.contains("float") && !s.contains("numeric"));
}

#[test]
fn invoice_cr082_no_bars_inserts_nothing() {
    let store = FakeStore::default();
    run(&store, &req("83", "{}")).unwrap();
    run(&store, &req("84", &bars(&[]))).unwrap();
    assert!(store.bars().is_empty());
    assert_eq!(store.events().len(), 2);
}

#[test]
fn invoice_cr082_duplicate_bar_no_is_2020_and_no_events() {
    let store = FakeStore::default();
    let err = run(
        &store,
        &req("83", &bars(&[("B1", "10000"), ("B1", "20000")])),
    )
    .unwrap_err();
    assert_eq!(err, InvoiceError::Check("duplicate bar_no"));
    assert_eq!(
        (err.code(), err.name(), err.http()),
        (2020, "INVOICE_CHECK", Some(400))
    );
    assert!(store.events().is_empty());
    assert!(store.bars().is_empty());
    assert!(!store.state().sql.contains(&sql::LEDGER_HEAD));
}

#[test]
fn invoice_cr082_bar_cap_is_2020_and_no_events() {
    let store = FakeStore::default();
    let names: Vec<String> = (0..129).map(|i| format!("B{i}")).collect();
    let list: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "1")).collect();
    let err = run(&store, &req("83", &bars(&list))).unwrap_err();
    assert_eq!((err.code(), err.http()), (2020, Some(400)));
    assert!(store.events().is_empty());
    assert!(store.bars().is_empty());
    // 128 bars fit.
    run(&store, &req("84", &bars(&list[..128]))).unwrap();
    assert_eq!(store.bars().len(), 128);
}

#[test]
fn invoice_cr082_store_mapping_cap_2020_issued_2024() {
    let cap = InvoiceError::from_store(StoreError::Raise {
        rule: INVOICE_BAR_CAP_RULE.to_owned(),
    });
    assert_eq!((cap.code(), cap.http()), (2020, Some(400)));
    let issued = InvoiceError::from_store(StoreError::Raise {
        rule: "invoice_issued".to_owned(),
    });
    assert_eq!(issued.code(), 2024);
    // Outside the bars step a 23505 stays 2019.
    assert_eq!(InvoiceError::from_store(StoreError::Unique).code(), 2019);
}

#[test]
fn invoice_cr082_current_new_cas_inherits_do_id() {
    assert!(
        sql::INVOICE_CURRENT_NEW_CAS
            .contains("do_id = COALESCE((SELECT do_id FROM invoice WHERE id = $2), do_id)")
    );
    // The parameters are unchanged: $1 new, $2 old, $3 chain root, $4 expected version.
    assert!(
        sql::INVOICE_CURRENT_NEW_CAS
            .contains("WHERE id = $1 AND status = 'RECEIVED' AND version = $4")
    );
    assert!(!sql::INVOICE_CURRENT_NEW_CAS.contains("$5"));
}

#[test]
fn invoice_cr082_confirm_new_row_carries_old_do_id() {
    // CR-104: the DO is reissued (rev 1) and the new invoice names the same DO.
    let store = seeded();
    store.update_inv(82, |r| r.do_id = Some(501));
    store.update_inv(83, |r| r.do_id = Some(501));
    store.seed_do(501);
    store.reissue_do(501);
    confirm(&store, &ui(82, 83, Some(TOKEN))).unwrap();
    let new = store.inv(83);
    assert_eq!(new.status, InvoiceStatus::Current);
    assert_eq!(new.do_id, Some(501));
    assert_eq!(store.inv(82).do_id, Some(501));
}

#[test]
fn invoice_cr082_live_do_key_ignores_party() {
    // Two CURRENT invoices on one DO clash even on different parties (uq_inv_live_do on do_id).
    let store = seeded();
    store.update_inv(82, |r| {
        r.do_id = Some(501);
        r.party_id = Some(8);
        r.booking_id = Some(42);
        r.chain_root_id = Some(82);
    });
    let mut other = crate::support::Inv::received(90, "90");
    other.do_id = Some(501);
    other.booking_id = None;
    store.state().invoices.insert(90, other);
    let (mut tx, _) = stub_tx();
    let err = block_on(toolaah_docs::invoice::first_current(
        &store, &mut tx, 90, 1, "ui:clerk",
    ))
    .unwrap_err();
    assert_eq!(err.code(), 2019);
    assert_eq!(store.inv(90).status, InvoiceStatus::Received);
}
