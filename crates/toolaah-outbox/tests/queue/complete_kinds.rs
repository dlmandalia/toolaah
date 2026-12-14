//! CR-150 `Queue::complete_kinds`: only a row whose kind is in the set becomes `DONE`; any other
//! kind is `NOT_FOUND`, the same as an unknown id, and the row is left unchanged.

use toolaah_outbox::queue::{BATCH, MemStore, Queue, RowState};
use toolaah_ports::{ErrorCode, Outbox, OutboxKind};
use toolaah_types::OutboxId;

use crate::{assert_err, clock, mem, queue, tx};

/// The kinds the bridge outbox source serves (core-bin `bridge::KINDS`).
const WA: [&str; 3] = ["wa_reply", "wa_react", "wa_file"];

/// Commits one `NEW` row per kind in `kinds`, due now, and returns their ids in order.
async fn rows(q: &Queue, store: &MemStore, kinds: &[OutboxKind]) -> Vec<OutboxId> {
    let mut t = tx(store);
    let mut ids = Vec::new();
    for &kind in kinds {
        ids.push(q.enqueue(&mut t, kind, "{}".to_string()).await.unwrap());
    }
    t.commit().await.unwrap();
    ids
}

/// Asserts `complete_kinds(id, WA)` is `NOT_FOUND` ("outbox row not found") and writes nothing.
async fn refused(q: &Queue, store: &MemStore, id: OutboxId) {
    let before = store.snapshot().unwrap();
    let err = q.complete_kinds(id, &WA).await.unwrap_err();
    assert_err(&err, ErrorCode::NotFound, None);
    assert_eq!(err.detail, "outbox row not found");
    assert_eq!(store.snapshot().unwrap(), before, "row {id:?} changed");
}

#[tokio::test]
async fn queue_complete_kinds_other_kind_new_is_not_found_unchanged() {
    let clock = clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    let ids = rows(&q, &store, &[OutboxKind::Holding, OutboxKind::Render]).await;
    for id in ids {
        refused(&q, &store, id).await;
        let row = store.snapshot().unwrap().into_iter().find(|r| r.id == id);
        assert_eq!(row.unwrap().state, RowState::New);
    }
}

#[tokio::test]
async fn queue_complete_kinds_other_kind_claimed_is_not_found_unchanged() {
    let clock = clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    let ids = rows(&q, &store, &[OutboxKind::Holding, OutboxKind::Render]).await;
    let mut batch = Vec::with_capacity(BATCH);
    q.claim_batch(&mut batch).await.unwrap();
    assert_eq!(batch.len(), 2);
    for id in ids {
        refused(&q, &store, id).await;
        let row = store.snapshot().unwrap().into_iter().find(|r| r.id == id);
        let row = row.unwrap();
        assert_eq!(row.state, RowState::Claimed);
        assert!(row.claim_until.is_some());
    }
}

#[tokio::test]
async fn queue_complete_kinds_wa_new_and_claimed_done_repeat_ok() {
    let clock = clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    let wa = [OutboxKind::WaReply, OutboxKind::WaReact, OutboxKind::WaFile];
    let claimed = rows(&q, &store, &wa).await;
    let mut batch = Vec::with_capacity(BATCH);
    q.claim_batch(&mut batch).await.unwrap();
    assert_eq!(batch.len(), 3);
    let new = rows(&q, &store, &wa).await;
    for id in claimed.into_iter().chain(new) {
        q.complete_kinds(id, &WA).await.unwrap();
        let done = store.snapshot().unwrap();
        let row = done.iter().find(|r| r.id == id).unwrap();
        assert_eq!(row.state, RowState::Done);
        assert_eq!(row.claim_until, None);
        // A repeat on the DONE row is Ok and writes nothing.
        q.complete_kinds(id, &WA).await.unwrap();
        assert_eq!(store.snapshot().unwrap(), done);
    }
}

#[tokio::test]
async fn queue_complete_kinds_unknown_is_not_found() {
    let clock = clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    rows(&q, &store, &[OutboxKind::WaReply]).await;
    refused(&q, &store, OutboxId::new(9_999)).await;
}
