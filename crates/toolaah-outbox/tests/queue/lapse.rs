//! CR-168 (D-648): a lapsed claim lease is a failed attempt. `Queue::claim_batch` first runs the
//! store's `expire_leases` with the `fail` rule (attempts +1, `NEW` after `backoff`, `DEAD` at
//! `MAX_ATTEMPTS`), then claims. Every row made `DEAD`, by a lapse or by `fail`, adds 1 to the
//! `DeadRows` counter and writes one ERROR line; `requeue_dead` puts `DEAD` rows back to `NEW`.

use std::sync::Arc;
use std::time::Duration;

use toolaah_clock::{Clock, FakeClock, UtcTime};
use toolaah_metrics::metrics::DeadRows;
use toolaah_outbox::queue::{
    BATCH, CLAIM_LEASE, ClaimedRow, DeadRow, MAX_ATTEMPTS, MemStore, OutboxStore, Queue, Row,
    RowState, backoff, dead_line,
};
use toolaah_ports::{Outbox, OutboxKind};
use toolaah_types::OutboxId;

use crate::{FixedJitter, clock, mem, tx};

const ONE_US: Duration = Duration::from_micros(1);

/// A queue on `store` with `jitter` and a fresh counter, and that counter.
fn counted(store: Arc<MemStore>, clock: &FakeClock, full: bool) -> (Queue, Arc<DeadRows>) {
    let dead = Arc::new(DeadRows::new());
    let q = Queue::new(
        store,
        Arc::new(clock.clone()),
        Arc::new(FixedJitter { full }),
    )
    .with_dead_rows(Arc::clone(&dead));
    (q, dead)
}

/// Commits one due row of `kind` with `payload`; its id.
async fn one(q: &Queue, store: &MemStore, kind: OutboxKind, payload: &str) -> OutboxId {
    let mut t = tx(store);
    let id = q.enqueue(&mut t, kind, payload.to_string()).await.unwrap();
    t.commit().await.unwrap();
    id
}

fn row(store: &MemStore, id: OutboxId) -> Row {
    store
        .snapshot()
        .unwrap()
        .into_iter()
        .find(|r| r.id == id)
        .unwrap()
}

fn ids(batch: &[ClaimedRow]) -> Vec<OutboxId> {
    batch.iter().map(|r| r.id).collect()
}

fn now(clock: &FakeClock) -> UtcTime {
    clock.now_utc()
}

/// Criterion 4: a lapsed lease is attempt 1; the row waits out `backoff(1)` as `NEW`, then is
/// handed out again with `attempts == 1`.
#[tokio::test]
async fn lapse_reclaim_counts_an_attempt_and_waits_the_backoff() {
    let clock = clock();
    let store = mem(&clock);
    let (q, dead) = counted(store.clone(), &clock, false);
    let id = one(&q, &store, OutboxKind::WaReply, r#"{"chat_jid":"g1"}"#).await;
    let mut batch = Vec::with_capacity(BATCH);
    q.claim_batch(&mut batch).await.unwrap();
    assert_eq!(ids(&batch), [id]);
    assert_eq!(batch[0].attempts, 0);

    // A live lease is neither counted nor handed out.
    clock.advance(CLAIM_LEASE - ONE_US);
    q.claim_batch(&mut batch).await.unwrap();
    assert!(batch.is_empty());
    assert_eq!(row(&store, id).state, RowState::Claimed);
    assert_eq!(row(&store, id).attempts, 0);

    clock.advance(Duration::from_secs(1) + ONE_US);
    let next = q.claim_batch(&mut batch).await.unwrap();
    assert!(batch.is_empty(), "handed out before its backoff");
    let r = row(&store, id);
    let wait = backoff(1, &FixedJitter { full: false });
    assert_eq!(r.state, RowState::New);
    assert_eq!(r.attempts, 1);
    assert_eq!(r.claim_until, None);
    assert_eq!(r.due_at, now(&clock).checked_add(wait).unwrap());
    assert_eq!(next, Some(r.due_at), "the backoff is the next due time");

    clock.advance(wait - ONE_US);
    q.claim_batch(&mut batch).await.unwrap();
    assert!(batch.is_empty());
    clock.advance(ONE_US);
    q.claim_batch(&mut batch).await.unwrap();
    assert_eq!(ids(&batch), [id]);
    assert_eq!(batch[0].attempts, 1);
    assert_eq!(row(&store, id).state, RowState::Claimed);
    assert_eq!(dead.get(), 0);
}

/// Criteria 5 and 6: after lapse k (1..9) the row is due `backoff(k)` later (1, 2, 4 … 256 s
/// with zero jitter; +10 % with full jitter); the 10th lapse makes it `DEAD` with attempts 10,
/// counted once, and it is never handed out again.
#[tokio::test]
async fn lapse_backoff_follows_the_rule_and_the_tenth_is_dead() {
    for full in [false, true] {
        let clock = clock();
        let store = mem(&clock);
        let (q, dead) = counted(store.clone(), &clock, full);
        let id = one(&q, &store, OutboxKind::WaReply, r#"{"chat_jid":"g1"}"#).await;
        let jitter = FixedJitter { full };
        let mut batch = Vec::with_capacity(BATCH);
        let mut waits = Vec::new();
        for k in 1..MAX_ATTEMPTS {
            q.claim_batch(&mut batch).await.unwrap();
            assert_eq!(ids(&batch), [id], "lapse {k}");
            assert_eq!(batch[0].attempts, k - 1);
            clock.advance(CLAIM_LEASE);
            q.claim_batch(&mut batch).await.unwrap();
            assert!(batch.is_empty(), "lapse {k}");
            let r = row(&store, id);
            assert_eq!((r.state, r.attempts), (RowState::New, k));
            let wait = Duration::from_micros(
                u64::try_from(r.due_at.unix_micros() - now(&clock).unix_micros()).unwrap(),
            );
            assert_eq!(wait, backoff(k, &jitter), "lapse {k}");
            waits.push(wait);
            clock.advance(wait);
        }
        if !full {
            let secs: Vec<u64> = waits.iter().map(Duration::as_secs).collect();
            assert_eq!(secs, [1, 2, 4, 8, 16, 32, 64, 128, 256]);
        }
        q.claim_batch(&mut batch).await.unwrap();
        assert_eq!(batch[0].attempts, MAX_ATTEMPTS - 1);
        assert_eq!(dead.get(), 0);
        clock.advance(CLAIM_LEASE);
        let next = q.claim_batch(&mut batch).await.unwrap();
        assert!(batch.is_empty());
        assert_eq!(next, None);
        let r = row(&store, id);
        assert_eq!(r.state, RowState::Dead);
        assert_eq!(r.attempts, MAX_ATTEMPTS);
        assert_eq!(r.claim_until, None);
        assert_eq!(dead.get(), 1, "counted once");

        clock.advance(Duration::from_secs(86_400));
        q.claim_batch(&mut batch).await.unwrap();
        assert!(batch.is_empty(), "DEAD row handed out");
        assert_eq!(dead.get(), 1, "a DEAD row is counted once");
    }
}

/// Criterion 6: a `Queue::fail` that makes a row `DEAD` adds exactly 1 to the same counter; a
/// retrying `fail` and a `fail` on a final row add nothing.
#[tokio::test]
async fn fail_to_dead_adds_one_to_the_counter() {
    let clock = clock();
    let store = mem(&clock);
    let (q, dead) = counted(store.clone(), &clock, false);
    let id = one(&q, &store, OutboxKind::VaultDeliver, "{}").await;
    for _ in 1..MAX_ATTEMPTS {
        q.fail(id).await.unwrap();
    }
    assert_eq!(dead.get(), 0);
    q.fail(id).await.unwrap();
    assert_eq!(row(&store, id).state, RowState::Dead);
    assert_eq!(dead.get(), 1);
    q.fail(id).await.unwrap();
    q.complete(id).await.unwrap();
    assert_eq!(dead.get(), 1, "a final row is not counted again");
}

/// Criterion 6: the ERROR line names the id, kind, attempts and total, and no payload text.
#[test]
fn dead_line_names_id_and_kind_without_payload() {
    let row = DeadRow {
        id: OutboxId::new(42),
        kind: "wa_reply",
        attempts: 10,
    };
    let line = dead_line(&row, 3);
    assert_eq!(
        line,
        "toolaah-core-bin: ERROR outbox row 42 kind wa_reply DEAD after 10 attempts; \
         outbox_dead_total=3"
    );
    assert!(!line.contains("chat_jid"));
}

/// `MemStore::expire_leases`: only lapsed `CLAIMED` rows, at most `limit`, never a row locked by
/// an open txn; `DEAD` rows are appended to `out`, the others go back to `NEW`.
#[tokio::test]
async fn mem_expire_leases_limit_lock_and_output() {
    let clock = clock();
    let store = mem(&clock);
    let (q, _) = counted(store.clone(), &clock, false);
    let mut all = Vec::new();
    for _ in 0..4 {
        all.push(one(&q, &store, OutboxKind::Render, r#"{"secret":"x"}"#).await);
    }
    let mut out = Vec::new();
    store.claim(3, CLAIM_LEASE, &mut Vec::new()).await.unwrap();
    clock.advance(CLAIM_LEASE);
    let mut held = tx(&store);
    store.mark_done(&mut held, all[2]).await.unwrap();

    let retry = |_: u32| Some(Duration::from_secs(5));
    store.expire_leases(1, &retry, &mut out).await.unwrap();
    assert!(out.is_empty());
    let states: Vec<(RowState, u32)> = all
        .iter()
        .map(|&id| (row(&store, id).state, row(&store, id).attempts))
        .collect();
    assert_eq!(
        states,
        [
            (RowState::New, 1),
            (RowState::Claimed, 0),
            (RowState::Claimed, 0),
            (RowState::New, 0)
        ],
        "limit 1, oldest first"
    );

    store
        .expire_leases(BATCH, &|_| None, &mut out)
        .await
        .unwrap();
    assert_eq!(
        out,
        [DeadRow {
            id: all[1],
            kind: "render",
            attempts: 1
        }],
        "the row locked by the open txn is skipped"
    );
    drop(held);
    assert_eq!(row(&store, all[2]).state, RowState::Claimed);
    assert_eq!(row(&store, all[1]).claim_until, None);
}

/// `OutboxStore::fail` reports the row it made `DEAD`, and only that.
#[tokio::test]
async fn mem_fail_reports_the_dead_row() {
    let clock = clock();
    let store = mem(&clock);
    let (q, _) = counted(store.clone(), &clock, false);
    let id = one(&q, &store, OutboxKind::Digest, "{}").await;
    let retry = |_: u32| Some(Duration::from_secs(1));
    assert_eq!(store.fail(id, &retry).await.unwrap(), None);
    assert_eq!(
        store.fail(id, &|_| None).await.unwrap(),
        Some(DeadRow {
            id,
            kind: "digest",
            attempts: 2
        })
    );
    assert_eq!(
        store.fail(id, &|_| None).await.unwrap(),
        None,
        "already DEAD"
    );
}

/// Criterion 7: `requeue_dead` returns only the `DEAD` ids it changed; the row is `NEW`, attempts
/// 0, due now, and claimed next; `DONE` and unknown ids are left alone; a repeat returns `[]`.
#[tokio::test]
async fn requeue_dead_puts_dead_rows_back_to_new() {
    let clock = clock();
    let store = mem(&clock);
    let (q, dead) = counted(store.clone(), &clock, false);
    let gone = one(&q, &store, OutboxKind::WaReply, "{}").await;
    let done = one(&q, &store, OutboxKind::WaReply, "{}").await;
    for _ in 0..MAX_ATTEMPTS {
        q.fail(gone).await.unwrap();
    }
    q.complete(done).await.unwrap();
    assert_eq!(row(&store, gone).state, RowState::Dead);
    clock.advance(Duration::from_secs(3_600));
    let done_before = row(&store, done);
    let unknown = OutboxId::new(9_999);

    let got = q.requeue_dead(&[unknown, gone, done]).await.unwrap();
    assert_eq!(got, [gone]);
    let r = row(&store, gone);
    assert_eq!(r.state, RowState::New);
    assert_eq!(r.attempts, 0);
    assert_eq!(r.due_at, now(&clock));
    assert_eq!(r.claim_until, None);
    assert_eq!(row(&store, done), done_before);

    let mut batch = Vec::with_capacity(BATCH);
    q.claim_batch(&mut batch).await.unwrap();
    assert_eq!(ids(&batch), [gone]);
    assert_eq!(batch[0].attempts, 0);

    assert!(q.requeue_dead(&[gone, done]).await.unwrap().is_empty());
    assert_eq!(dead.get(), 1, "requeue does not lower the counter");
}
