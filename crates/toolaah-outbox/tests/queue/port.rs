//! `Outbox::enqueue` through the port, SKIP LOCKED claims, finish rules and the F11 wake
//! (03-hld-modules §2 M21; contracts/sql/0012_outbox.sql; 04-lld/01-budgets-core M21).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::Notify;
use toolaah_outbox::queue::{
    BACKOFF_CAP, BATCH, CLAIM_LEASE, ClaimedRow, DeadRow, MAX_ATTEMPTS, MemStore, OutboxStore,
    Queue, RowState, backoff, kind_str,
};
use toolaah_ports::{Error, Outbox, OutboxKind, Tx};
use toolaah_types::OutboxId;

use crate::{FixedJitter, at, clock, mem, queue, tx};

const KINDS: [(OutboxKind, &str); 10] = [
    (OutboxKind::WaReply, "wa_reply"),
    (OutboxKind::WaReact, "wa_react"),
    (OutboxKind::WaFile, "wa_file"),
    (OutboxKind::Holding, "holding"),
    (OutboxKind::Render, "render"),
    (OutboxKind::Reallot, "reallot"),
    (OutboxKind::VaultDeliver, "vault_deliver"),
    (OutboxKind::SheetMirror, "sheet_mirror"),
    (OutboxKind::Digest, "digest"),
    (OutboxKind::Reminder, "reminder"),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queue_implements_port_against_mock() {
    queue_enqueue_commit_and_rollback().await;
    queue_kinds_map().await;
    queue_batch_limit_and_order().await;
    queue_concurrent_claimers_disjoint().await;
    queue_expired_claim_reclaimed().await;
    queue_not_due_reports_earliest().await;
    queue_backoff_values();
    queue_tenth_fail_dead().await;
    queue_finish_done_is_noop().await;
    queue_wake_during_claim_not_lost().await;
}

async fn queue_enqueue_commit_and_rollback() {
    let clock = clock();
    let store = mem(&clock);
    let port: Arc<dyn Outbox> = Arc::new(queue(store.clone(), &clock));

    let mut t = tx(&store);
    let id = port
        .enqueue(&mut t, OutboxKind::WaReply, r#"{"to":"g1"}"#.to_string())
        .await
        .unwrap();
    assert!(
        store.snapshot().unwrap().is_empty(),
        "visible before commit"
    );
    t.commit().await.unwrap();
    let rows = store.snapshot().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, id);
    assert_eq!(rows[0].kind, "wa_reply");
    assert_eq!(rows[0].payload, r#"{"to":"g1"}"#);
    assert_eq!(rows[0].state, RowState::New);
    assert_eq!(rows[0].attempts, 0);
    assert_eq!(rows[0].due_at, crate::T0);
    assert_eq!(rows[0].claim_until, None);

    // A dropped txn leaves no row.
    let by_ref: &dyn Outbox = &*port;
    let mut t = tx(&store);
    by_ref
        .enqueue(&mut t, OutboxKind::Render, "{}".to_string())
        .await
        .unwrap();
    drop(t);
    assert_eq!(store.snapshot().unwrap().len(), 1);
}

async fn queue_kinds_map() {
    let clock = clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    let mut t = tx(&store);
    for (kind, name) in KINDS {
        assert_eq!(kind_str(kind).unwrap(), name);
        q.enqueue(&mut t, kind, "{}".to_string()).await.unwrap();
    }
    t.commit().await.unwrap();
    let kinds: Vec<&str> = store.snapshot().unwrap().iter().map(|r| r.kind).collect();
    assert_eq!(kinds, KINDS.map(|(_, name)| name).to_vec());
}

async fn queue_batch_limit_and_order() {
    let clock = clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    // 40 rows with due times in reverse id order, so due order differs from id order.
    let mut ids = Vec::new();
    for i in 0..40u64 {
        let mut t = tx(&store);
        let elapsed = Duration::from_secs(i);
        ids.push(
            q.enqueue_holding(&mut t, "{}".to_string(), elapsed)
                .await
                .unwrap(),
        );
        t.commit().await.unwrap();
    }
    clock.advance(Duration::from_secs(60));
    let mut batch = Vec::with_capacity(BATCH);
    q.claim_batch(&mut batch).await.unwrap();
    assert_eq!(batch.len(), BATCH);
    let due_order: Vec<OutboxId> = ids.iter().rev().copied().collect();
    assert_eq!(
        batch.iter().map(|r| r.id).collect::<Vec<_>>(),
        due_order[..32]
    );
    let cap = batch.capacity();
    assert!(cap >= BATCH);
    q.claim_batch(&mut batch).await.unwrap();
    assert_eq!(
        batch.iter().map(|r| r.id).collect::<Vec<_>>(),
        due_order[32..]
    );
    assert_eq!(batch.capacity(), cap, "batch Vec reallocated");
    q.claim_batch(&mut batch).await.unwrap();
    assert!(batch.is_empty());
    assert_eq!(batch.capacity(), cap);
}

async fn queue_concurrent_claimers_disjoint() {
    let clock = clock();
    let store = mem(&clock);
    let q = Arc::new(queue(store.clone(), &clock));
    let mut t = tx(&store);
    let mut all = BTreeSet::new();
    for _ in 0..50 {
        all.insert(
            q.enqueue(&mut t, OutboxKind::WaReply, "{}".to_string())
                .await
                .unwrap(),
        );
    }
    t.commit().await.unwrap();

    let workers: Vec<_> = (0..2)
        .map(|_| {
            let q = Arc::clone(&q);
            tokio::spawn(async move {
                let mut got = Vec::new();
                let mut batch = Vec::with_capacity(BATCH);
                loop {
                    q.claim_batch(&mut batch).await.unwrap();
                    if batch.is_empty() {
                        return got;
                    }
                    got.extend(batch.iter().map(|r| r.id));
                    tokio::task::yield_now().await;
                }
            })
        })
        .collect();
    let mut union = BTreeSet::new();
    for w in workers {
        for id in w.await.unwrap() {
            assert!(union.insert(id), "row {id:?} claimed twice");
        }
    }
    assert_eq!(union, all);
}

async fn queue_expired_claim_reclaimed() {
    let clock = clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    let mut t = tx(&store);
    let id = q
        .enqueue(&mut t, OutboxKind::Digest, "{}".to_string())
        .await
        .unwrap();
    t.commit().await.unwrap();
    let mut batch = Vec::with_capacity(BATCH);
    q.claim_batch(&mut batch).await.unwrap();
    assert_eq!(batch.len(), 1);
    let row = &store.snapshot().unwrap()[0];
    assert_eq!(row.state, RowState::Claimed);
    assert_eq!(row.claim_until, Some(at(CLAIM_LEASE)));

    // A live claim is skipped, not waited on.
    clock.advance(CLAIM_LEASE - Duration::from_micros(1));
    let next = q.claim_batch(&mut batch).await.unwrap();
    assert!(batch.is_empty());
    assert_eq!(next, None, "live claims have no due time");
    // CR-168: the lapsed lease is attempt 1; the row is handed out again after `backoff(1)`.
    clock.advance(Duration::from_micros(1));
    q.claim_batch(&mut batch).await.unwrap();
    assert!(
        batch.is_empty(),
        "lapsed claim handed out before its backoff"
    );
    clock.advance(backoff(1, &FixedJitter { full: false }));
    q.claim_batch(&mut batch).await.unwrap();
    assert_eq!(batch.iter().map(|r| r.id).collect::<Vec<_>>(), vec![id]);
    assert_eq!(batch[0].attempts, 1);
}

async fn queue_not_due_reports_earliest() {
    let clock = clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    let mut t = tx(&store);
    q.enqueue_holding(&mut t, "{}".to_string(), Duration::from_secs(5))
        .await
        .unwrap();
    q.enqueue_holding(&mut t, "{}".to_string(), Duration::from_secs(30))
        .await
        .unwrap();
    t.commit().await.unwrap();
    let mut batch = Vec::with_capacity(BATCH);
    let next = q.claim_batch(&mut batch).await.unwrap();
    assert!(batch.is_empty());
    assert_eq!(next, Some(at(Duration::from_secs(15))));
}

fn queue_backoff_values() {
    let zero = FixedJitter { full: false };
    let full = FixedJitter { full: true };
    let want = [1, 2, 4, 8, 16, 32, 64, 128, 256, 300];
    for (n, secs) in (1..=10u32).zip(want) {
        let base = Duration::from_secs(secs);
        assert_eq!(backoff(n, &zero), base, "attempt {n}");
        assert_eq!(backoff(n, &full), base + base / 10, "attempt {n}");
    }
    assert_eq!(backoff(u32::MAX, &zero), BACKOFF_CAP);
}

async fn queue_tenth_fail_dead() {
    let clock = clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    let mut t = tx(&store);
    let id = q
        .enqueue(&mut t, OutboxKind::VaultDeliver, "{}".to_string())
        .await
        .unwrap();
    t.commit().await.unwrap();
    let mut batch = Vec::with_capacity(BATCH);
    for n in 1..MAX_ATTEMPTS {
        q.claim_batch(&mut batch).await.unwrap();
        assert_eq!(batch.len(), 1, "attempt {n}");
        assert_eq!(batch[0].attempts, n - 1);
        q.fail(id).await.unwrap();
        let row = &store.snapshot().unwrap()[0];
        assert_eq!(row.state, RowState::New);
        assert_eq!(row.attempts, n);
        assert_eq!(row.claim_until, None);
        let wait = backoff(n, &FixedJitter { full: false });
        let now = clock_now(&clock);
        assert_eq!(row.due_at, now.checked_add(wait).unwrap());
        clock.advance(wait);
    }
    q.claim_batch(&mut batch).await.unwrap();
    q.fail(id).await.unwrap();
    let row = &store.snapshot().unwrap()[0];
    assert_eq!(row.state, RowState::Dead);
    assert_eq!(row.attempts, MAX_ATTEMPTS);
    clock.advance(Duration::from_secs(86_400));
    let next = q.claim_batch(&mut batch).await.unwrap();
    assert!(batch.is_empty(), "DEAD row claimed");
    assert_eq!(next, None);
    // Finishing a DEAD row changes nothing.
    let before = store.snapshot().unwrap();
    q.fail(id).await.unwrap();
    q.complete(id).await.unwrap();
    assert_eq!(store.snapshot().unwrap(), before);
}

fn clock_now(clock: &toolaah_clock::FakeClock) -> toolaah_clock::UtcTime {
    toolaah_clock::Clock::now_utc(clock)
}

async fn queue_finish_done_is_noop() {
    let clock = clock();
    let store = mem(&clock);
    let q = queue(store.clone(), &clock);
    let mut t = tx(&store);
    let id = q
        .enqueue(&mut t, OutboxKind::SheetMirror, "{}".to_string())
        .await
        .unwrap();
    t.commit().await.unwrap();
    let mut batch = Vec::with_capacity(BATCH);
    q.claim_batch(&mut batch).await.unwrap();
    q.complete(id).await.unwrap();
    let before = store.snapshot().unwrap();
    assert_eq!(before[0].state, RowState::Done);
    q.complete(id).await.unwrap();
    q.fail(id).await.unwrap();
    assert_eq!(store.snapshot().unwrap(), before);
    clock.advance(Duration::from_secs(3600));
    q.claim_batch(&mut batch).await.unwrap();
    assert!(batch.is_empty(), "DONE row claimed");
}

/// Store whose first claim commits a pending producer txn and fires `notify_waiters` while the
/// claim runs, after the claim itself found nothing: the race F11 guards.
struct WakeDuringClaim {
    inner: Arc<MemStore>,
    producer: Mutex<Option<Box<dyn Tx>>>,
    wake: Mutex<Option<Arc<Notify>>>,
}

#[async_trait]
impl OutboxStore for WakeDuringClaim {
    async fn insert(
        &self,
        tx: &mut Box<dyn Tx>,
        kind: &'static str,
        payload: String,
        delay: Duration,
    ) -> Result<OutboxId, Error> {
        self.inner.insert(tx, kind, payload, delay).await
    }

    async fn claim(
        &self,
        limit: usize,
        lease: Duration,
        out: &mut Vec<ClaimedRow>,
    ) -> Result<(), Error> {
        let producer = self.producer.lock().unwrap().take();
        self.inner.claim(limit, lease, out).await?;
        if let Some(producer) = producer {
            producer.commit().await?;
            let wake = self.wake.lock().unwrap().clone().unwrap();
            wake.notify_waiters();
        }
        Ok(())
    }

    async fn complete(&self, id: OutboxId) -> Result<(), Error> {
        self.inner.complete(id).await
    }

    async fn complete_kinds(&self, id: OutboxId, kinds: &[&'static str]) -> Result<(), Error> {
        self.inner.complete_kinds(id, kinds).await
    }

    async fn fail(
        &self,
        id: OutboxId,
        retry: &(dyn Fn(u32) -> Option<Duration> + Sync),
    ) -> Result<Option<DeadRow>, Error> {
        self.inner.fail(id, retry).await
    }

    async fn expire_leases(
        &self,
        limit: usize,
        retry: &(dyn Fn(u32) -> Option<Duration> + Sync),
        out: &mut Vec<DeadRow>,
    ) -> Result<(), Error> {
        self.inner.expire_leases(limit, retry, out).await
    }

    async fn requeue_dead(&self, ids: &[OutboxId]) -> Result<Vec<OutboxId>, Error> {
        self.inner.requeue_dead(ids).await
    }

    async fn mark_done(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<(), Error> {
        self.inner.mark_done(tx, id).await
    }

    async fn next_due(&self) -> Result<Option<toolaah_clock::UtcTime>, Error> {
        self.inner.next_due().await
    }
}

async fn queue_wake_during_claim_not_lost() {
    let clock = clock();
    let inner = mem(&clock);
    let store = Arc::new(WakeDuringClaim {
        inner: inner.clone(),
        producer: Mutex::new(None),
        wake: Mutex::new(None),
    });
    let q = Queue::new(
        store.clone(),
        Arc::new(clock.clone()),
        Arc::new(FixedJitter { full: false }),
    );
    *store.wake.lock().unwrap() = Some(q.notifier());

    // Staged but uncommitted: the enqueue's early wake is only a hint and finds nothing.
    let mut producer = tx(&inner);
    let id = q
        .enqueue(&mut producer, OutboxKind::WaFile, "{}".to_string())
        .await
        .unwrap();
    // Take the permit that wake left, so only the wake fired during the claim can end the wait.
    q.notifier().notified().await;
    let mut batch = Vec::with_capacity(BATCH);
    q.claim_batch(&mut batch).await.unwrap();
    assert!(batch.is_empty(), "uncommitted row claimed");
    *store.producer.lock().unwrap() = Some(producer);

    // The commit + notify_waiters lands during the claim; the armed wake must not be lost.
    tokio::time::timeout(Duration::from_secs(10), q.next_batch(&mut batch))
        .await
        .expect("wake fired during the claim was lost")
        .unwrap();
    assert_eq!(batch.iter().map(|r| r.id).collect::<Vec<_>>(), vec![id]);
}
