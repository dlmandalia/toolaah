//! `PgExtraBilledStore`: one `Ledger::append` per event, result returned unchanged.
//! `ExtraBilledStore` is not compiled until U2.52 adds `src/invoice/mod.rs`, so this calls the
//! inherent `append_event` (evidence/U2.00g/defects.md D-1).

use std::sync::Arc;

use toolaah_docs::pg::PgExtraBilledStore;
use toolaah_ports::{Error, ErrorCode, MockLedger, MockTx, NewEvent, Source, Tx, UtcTime};
use toolaah_types::{EventSeq, Version};

fn event() -> NewEvent {
    let mut e = NewEvent::new(
        UtcTime::from_unix_micros(1_764_288_000_000_000),
        "ui",
        Source::Ui,
        "extra_short_settlement",
        "trade",
        "7",
        Version::new(1),
    );
    e.after = Some("{\"kind\":\"EXTRA_BILLED\"}".to_owned());
    e
}

/// A `Tx` that must not be used by the store itself.
fn untouched_tx() -> Box<dyn Tx> {
    let mut tx = MockTx::new();
    tx.expect_execute().never();
    tx.expect_fetch_i64().never();
    tx.expect_commit().never();
    Box::new(tx)
}

#[tokio::test]
async fn append_event_calls_ledger_once() {
    let want = event();
    let mut ledger = MockLedger::new();
    let expected = want.clone();
    ledger
        .expect_append()
        .withf(move |_, ev| *ev == expected)
        .times(1)
        .returning(|_, _| Ok(EventSeq::new(42)));
    let store = PgExtraBilledStore::new(Arc::new(ledger));
    let mut tx = untouched_tx();
    assert_eq!(
        store.append_event(&mut tx, want).await,
        Ok(EventSeq::new(42))
    );
}

#[tokio::test]
async fn append_event_returns_ledger_error_unchanged() {
    let err = Error::new(ErrorCode::RetryExhausted, "ledger head");
    let mut ledger = MockLedger::new();
    let e = err.clone();
    ledger
        .expect_append()
        .times(1)
        .returning(move |_, _| Err(e.clone()));
    let store = PgExtraBilledStore::new(Arc::new(ledger));
    let mut tx = untouched_tx();
    assert_eq!(store.append_event(&mut tx, event()).await, Err(err));
}
