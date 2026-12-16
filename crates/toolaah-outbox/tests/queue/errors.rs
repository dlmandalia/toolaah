//! Typed errors with zero writes: bad payload, unknown id, store failure (04-lld/00-error-codes §1, §3).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use toolaah_clock::UtcTime;
use toolaah_outbox::queue::{BATCH, ClaimedRow, DeadRow, MemStore, OutboxStore};
use toolaah_ports::{Error, ErrorCode, Outbox, OutboxKind, Tx};
use toolaah_types::OutboxId;

use crate::{assert_err, clock, mem, queue, tx};

/// Store that answers every call with `INTERNAL`, writing nothing.
struct Broken;

fn broken() -> Error {
    Error::new(ErrorCode::Internal, "store down")
}

#[async_trait]
impl OutboxStore for Broken {
    async fn insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        _kind: &'static str,
        _payload: String,
        _delay: Duration,
    ) -> Result<OutboxId, Error> {
        Err(broken())
    }

    async fn claim(
        &self,
        _limit: usize,
        _lease: Duration,
        _out: &mut Vec<ClaimedRow>,
    ) -> Result<(), Error> {
        Err(broken())
    }

    async fn complete(&self, _id: OutboxId) -> Result<(), Error> {
        Err(broken())
    }

    async fn complete_kinds(&self, _id: OutboxId, _kinds: &[&'static str]) -> Result<(), Error> {
        Err(broken())
    }

    async fn fail(
        &self,
        _id: OutboxId,
        _retry: &(dyn Fn(u32) -> Option<Duration> + Sync),
    ) -> Result<Option<DeadRow>, Error> {
        Err(broken())
    }

    async fn expire_leases(
        &self,
        _limit: usize,
        _retry: &(dyn Fn(u32) -> Option<Duration> + Sync),
        _out: &mut Vec<DeadRow>,
    ) -> Result<(), Error> {
        Err(broken())
    }

    async fn requeue_dead(&self, _ids: &[OutboxId]) -> Result<Vec<OutboxId>, Error> {
        Err(broken())
    }

    async fn mark_done(&self, _tx: &mut Box<dyn Tx>, _id: OutboxId) -> Result<(), Error> {
        Err(broken())
    }

    async fn next_due(&self) -> Result<Option<UtcTime>, Error> {
        Err(broken())
    }
}

/// A store with one committed NEW row, so a write would show in the snapshot.
async fn seeded() -> (toolaah_clock::FakeClock, Arc<MemStore>, OutboxId) {
    let clock = clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    let mut t = tx(&store);
    let id = q
        .enqueue(&mut t, OutboxKind::WaReply, "{}".to_string())
        .await
        .unwrap();
    t.commit().await.unwrap();
    (clock, store, id)
}

#[tokio::test]
async fn queue_errors_typed_zero_writes() {
    let (clock, store, _) = seeded().await;
    let q = queue(store.clone(), &clock);
    let before = store.snapshot().unwrap();

    // Invalid JSON: VALIDATION on `payload`, nothing staged even after commit.
    for bad in ["", "{", "not json", r#"{"a":1,}"#, "{} {}"] {
        let mut t = tx(&store);
        let err = q
            .enqueue(&mut t, OutboxKind::Render, bad.to_string())
            .await
            .unwrap_err();
        assert_err(&err, ErrorCode::Validation, Some("payload"));
        let mut t2 = tx(&store);
        let err = q
            .enqueue_holding(&mut t2, bad.to_string(), Duration::ZERO)
            .await
            .unwrap_err();
        assert_err(&err, ErrorCode::Validation, Some("payload"));
        t.commit().await.unwrap();
        t2.commit().await.unwrap();
        assert_eq!(store.snapshot().unwrap(), before, "payload {bad:?} wrote");
    }

    // Unknown id: NOT_FOUND, nothing changed.
    let ghost = OutboxId::new(9_999);
    assert_err(
        &q.complete(ghost).await.unwrap_err(),
        ErrorCode::NotFound,
        None,
    );
    assert_err(&q.fail(ghost).await.unwrap_err(), ErrorCode::NotFound, None);
    let mut t = tx(&store);
    let err = q.holding_done(&mut t, ghost).await.unwrap_err();
    assert_err(&err, ErrorCode::NotFound, None);
    t.commit().await.unwrap();
    assert_eq!(store.snapshot().unwrap(), before);

    // A row staged in another open txn is not visible, so it is unknown too.
    let mut other = tx(&store);
    let staged = q
        .enqueue(&mut other, OutboxKind::Reminder, "{}".to_string())
        .await
        .unwrap();
    assert_err(
        &q.complete(staged).await.unwrap_err(),
        ErrorCode::NotFound,
        None,
    );
    drop(other);
    assert_eq!(store.snapshot().unwrap(), before);

    // A txn the store did not open: INTERNAL, nothing staged.
    let mut foreign: Box<dyn Tx> = Box::new(toolaah_ports::MockTx::new());
    let err = q
        .enqueue(&mut foreign, OutboxKind::Reminder, "{}".to_string())
        .await
        .unwrap_err();
    assert_err(&err, ErrorCode::Internal, None);
    assert_eq!(store.snapshot().unwrap(), before);

    // A failed commit publishes nothing.
    let mut inner = toolaah_ports::MockTx::new();
    inner
        .expect_commit()
        .returning(|| Err(Error::new(ErrorCode::QuorumLost, "no standby")));
    let mut t = store.begin(Box::new(inner));
    q.enqueue(&mut t, OutboxKind::Reallot, "{}".to_string())
        .await
        .unwrap();
    let err = t.commit().await.unwrap_err();
    assert_err(&err, ErrorCode::QuorumLost, None);
    assert_eq!(store.snapshot().unwrap(), before);

    // Seam failure: the store's code is passed through unchanged and the rows stay as they were.
    let q = queue(Arc::new(Broken), &clock);
    let mut batch = Vec::with_capacity(BATCH);
    let mut t = tx(&store);
    let got = q
        .enqueue(&mut t, OutboxKind::WaReply, "{}".to_string())
        .await
        .unwrap_err();
    assert_eq!(got, broken());
    let got = q
        .enqueue_holding(&mut t, "{}".to_string(), Duration::ZERO)
        .await
        .unwrap_err();
    assert_eq!(got, broken());
    assert_eq!(q.holding_done(&mut t, ghost).await.unwrap_err(), broken());
    assert_eq!(q.claim_batch(&mut batch).await.unwrap_err(), broken());
    assert_eq!(q.complete(ghost).await.unwrap_err(), broken());
    assert_eq!(q.fail(ghost).await.unwrap_err(), broken());
    assert_eq!(q.requeue_dead(&[ghost]).await.unwrap_err(), broken());
    t.commit().await.unwrap();
    assert_eq!(store.snapshot().unwrap(), before);
}
