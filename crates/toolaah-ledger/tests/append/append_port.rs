//! `append_event` fits the `toolaah_ports::Ledger` signature. The impl here is test-only; the
//! single production `impl Ledger` belongs to U1.0.

use std::sync::Arc;

use async_trait::async_trait;
use toolaah_ledger::append::append_event;
use toolaah_ports::{Error, ErrorCode, Ledger, MockLedger, MockTx, NewEvent, Tx};
use toolaah_types::EventSeq;

use crate::fake::{FakeDb, block_on, minimal_event};

/// Test-only `Ledger`: each append runs in its own fake txn and commits it.
struct FakeLedger {
    db: FakeDb,
}

#[async_trait]
impl Ledger for FakeLedger {
    async fn append(&self, _tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        let mut tx = self.db.begin();
        let seq = append_event(&mut tx, &event).await?;
        tx.commit();
        Ok(seq)
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        _event: NewEvent,
    ) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "reverse is U1.3"))
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "verify_chain is U1.3"))
    }
}

/// A caller written only against the port.
async fn record(ledger: &dyn Ledger, event: NewEvent) -> Result<EventSeq, Error> {
    let mut tx: Box<dyn Tx> = Box::new(MockTx::new());
    ledger.append(&mut tx, event).await
}

#[test]
fn append_implements_port_against_mock() {
    let db = FakeDb::genesis();
    let real: Arc<dyn Ledger> = Arc::new(FakeLedger { db: db.clone() });
    assert_eq!(
        block_on(record(real.as_ref(), minimal_event())),
        Ok(EventSeq::new(1))
    );
    assert_eq!(
        block_on(record(real.as_ref(), minimal_event())),
        Ok(EventSeq::new(2))
    );
    assert_eq!(db.committed().events.len(), 2);
    let mut tx: Box<dyn Tx> = Box::new(MockTx::new());
    let err = block_on(real.reverse(&mut tx, EventSeq::new(1), minimal_event())).unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(
        block_on(real.verify_chain()).unwrap_err().code,
        ErrorCode::Internal
    );

    let mut mock = MockLedger::new();
    mock.expect_append()
        .times(1)
        .returning(|_, _| Ok(EventSeq::new(1)));
    let mock: Arc<dyn Ledger> = Arc::new(mock);
    let fresh: Arc<dyn Ledger> = Arc::new(FakeLedger {
        db: FakeDb::genesis(),
    });
    assert_eq!(
        block_on(record(mock.as_ref(), minimal_event())),
        block_on(record(fresh.as_ref(), minimal_event()))
    );
}
