//! CR-168 (D-648) on `PgOutboxStore`: `expire_leases` gives lapsed `CLAIMED` rows the `fail` rule
//! (attempts +1, `NEW` after the wait, `DEAD` when `retry` says `None`), only for the store's kinds
//! and never for a live lease or a row locked elsewhere; `fail` reports the row it made `DEAD`;
//! `requeue_dead` puts `DEAD` rows back to `NEW`. "now" is DB `now()`, so lapses are made by
//! moving `claim_until` into the past with bound SQL.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use toolaah_clock::{FakeClock, UtcTime};
use toolaah_metrics::metrics::DeadRows;
use toolaah_outbox::queue::{BATCH, DeadRow, Jitter, MAX_ATTEMPTS, OutboxStore, Queue, backoff};
use toolaah_types::OutboxId;

use crate::{db_now, hold_outbox, must, seed, seed_kind, test_db, xmax};

const SEC: i64 = 1_000_000;

struct NoJitter;

impl Jitter for NoJitter {
    fn sample(&self, _max: Duration) -> Duration {
        Duration::ZERO
    }
}

/// Sets `attempts` of row `id`.
async fn set_attempts(pool: &sqlx::PgPool, id: OutboxId, n: i32) {
    sqlx::query("UPDATE outbox SET attempts = $2 WHERE id = $1")
        .bind(id.get())
        .bind(n)
        .execute(pool)
        .await
        .unwrap();
}

/// Ends row `id`'s lease now (`claim_until = now() - 1 us`).
async fn lapse(pool: &sqlx::PgPool, id: OutboxId) {
    sqlx::query("UPDATE outbox SET claim_until = now() - interval '1 microsecond' WHERE id = $1")
        .bind(id.get())
        .execute(pool)
        .await
        .unwrap();
}

/// Makes row `id` due now (`due_at = now()`).
async fn due_now(pool: &sqlx::PgPool, id: OutboxId) {
    sqlx::query("UPDATE outbox SET due_at = now() WHERE id = $1")
        .bind(id.get())
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn pg_expire_leases_retry_dead_and_untouched_rows() {
    let Some(db) = test_db("cr168_expire").await else {
        return;
    };
    let store = db.store();
    let retrying = seed(&db.pool, "CLAIMED", -10 * SEC, Some(-SEC)).await;
    set_attempts(&db.pool, retrying, 2).await;
    let dying = seed_kind(&db.pool, "render", "CLAIMED", -9 * SEC, Some(-SEC)).await;
    set_attempts(&db.pool, dying, 9).await;
    let live = seed(&db.pool, "CLAIMED", -10 * SEC, Some(30 * SEC)).await;
    let new = seed(&db.pool, "NEW", -10 * SEC, None).await;
    let done = seed(&db.pool, "DONE", -10 * SEC, None).await;
    let dead = seed(&db.pool, "DEAD", -10 * SEC, None).await;
    let others = [live, new, done, dead];
    let mut before = Vec::new();
    for id in others {
        before.push(must(&db.pool, id).await);
    }

    let calls = Mutex::new(Vec::new());
    let retry = |n: u32| {
        calls.lock().unwrap().push(n);
        (n < MAX_ATTEMPTS).then(|| Duration::from_secs(8))
    };
    let mut out = Vec::new();
    let t0 = db_now(&db.pool).await;
    store.expire_leases(BATCH, &retry, &mut out).await.unwrap();
    let t1 = db_now(&db.pool).await;
    assert_eq!(*calls.lock().unwrap(), [3, 10], "oldest due first");
    assert_eq!(
        out,
        [DeadRow {
            id: dying,
            kind: "render",
            attempts: 10
        }]
    );

    let row = must(&db.pool, retrying).await;
    assert_eq!((row.state.as_str(), row.attempts), ("NEW", 3));
    assert_eq!(row.claim_until, None);
    assert!(
        row.due_at >= t0 + 8 * SEC && row.due_at <= t1 + 8 * SEC,
        "{row:?}"
    );
    let row = must(&db.pool, dying).await;
    assert_eq!((row.state.as_str(), row.attempts), ("DEAD", 10));
    assert_eq!(row.claim_until, None);
    for (id, was) in others.into_iter().zip(before) {
        assert_eq!(must(&db.pool, id).await, was, "row {id:?} changed");
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_expire_leases_limit_and_skip_locked() {
    let Some(db) = test_db("cr168_expire_limit").await else {
        return;
    };
    let store = db.store();
    let a = seed(&db.pool, "CLAIMED", -30 * SEC, Some(-SEC)).await;
    let b = seed(&db.pool, "CLAIMED", -20 * SEC, Some(-SEC)).await;
    let c = seed(&db.pool, "CLAIMED", -10 * SEC, Some(-SEC)).await;
    let retry = |_: u32| Some(Duration::from_secs(5));
    let mut out = Vec::new();

    let holder = hold_outbox(&db.pool, a).await;
    store.expire_leases(1, &retry, &mut out).await.unwrap();
    assert_eq!(must(&db.pool, a).await.state, "CLAIMED", "locked: skipped");
    assert_eq!(must(&db.pool, b).await.attempts, 1, "oldest unlocked first");
    assert_eq!(must(&db.pool, c).await.state, "CLAIMED", "limit 1");
    drop(holder);

    store.expire_leases(0, &retry, &mut out).await.unwrap();
    assert_eq!(must(&db.pool, a).await.state, "CLAIMED", "limit 0");
    store.expire_leases(BATCH, &retry, &mut out).await.unwrap();
    for id in [a, b, c] {
        let row = must(&db.pool, id).await;
        assert_eq!((row.state.as_str(), row.attempts), ("NEW", 1), "{id:?}");
    }
    assert!(out.is_empty());

    // A retry wait that overflows on the second row is INTERNAL, and the first row's update is
    // rolled back with it.
    let d = seed(&db.pool, "CLAIMED", -40 * SEC, Some(-SEC)).await;
    let e = seed(&db.pool, "CLAIMED", -35 * SEC, Some(-SEC)).await;
    set_attempts(&db.pool, e, 5).await;
    let was = (must(&db.pool, d).await, must(&db.pool, e).await);
    let overflow = |n: u32| {
        Some(if n == 1 {
            Duration::from_secs(1)
        } else {
            Duration::MAX
        })
    };
    let err = store.expire_leases(BATCH, &overflow, &mut out).await;
    assert_eq!(err.unwrap_err().code, toolaah_ports::ErrorCode::Internal);
    assert_eq!((must(&db.pool, d).await, must(&db.pool, e).await), was);
    assert!(out.is_empty());
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_fail_reports_the_dead_row() {
    let Some(db) = test_db("cr168_fail_dead").await else {
        return;
    };
    let store = db.store();
    let id = seed_kind(&db.pool, "digest", "CLAIMED", -SEC, Some(30 * SEC)).await;
    assert_eq!(
        store
            .fail(id, &|_| Some(Duration::from_secs(1)))
            .await
            .unwrap(),
        None
    );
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
    db.drop_schema().await;
}

/// Criteria 4-6 through `Queue` on Postgres: each lapse k is attempt k, due `backoff(k)` after
/// DB now (1, 2, 4 … 256 s); the 10th lapse is `DEAD`, counted once, never handed out again.
#[tokio::test]
async fn pg_queue_lapses_back_off_then_dead_counted_once() {
    let Some(db) = test_db("cr168_queue_lapse").await else {
        return;
    };
    let clock = Arc::new(FakeClock::new(UtcTime::from_unix_micros(
        1_800_000_000_000_000,
    )));
    let dead = Arc::new(DeadRows::new());
    let q =
        Queue::new(Arc::new(db.store()), clock, Arc::new(NoJitter)).with_dead_rows(dead.clone());
    let id = seed(&db.pool, "NEW", -SEC, None).await;
    let mut batch = Vec::new();
    for k in 1..MAX_ATTEMPTS {
        q.claim_batch(&mut batch).await.unwrap();
        assert_eq!(batch.len(), 1, "lapse {k}");
        assert_eq!(batch[0].attempts, k - 1);
        lapse(&db.pool, id).await;
        let t0 = db_now(&db.pool).await;
        q.claim_batch(&mut batch).await.unwrap();
        let t1 = db_now(&db.pool).await;
        assert!(batch.is_empty(), "lapse {k}: handed out before its backoff");
        let row = must(&db.pool, id).await;
        assert_eq!((row.state.as_str(), row.attempts), ("NEW", k as i32));
        assert_eq!(row.claim_until, None);
        let wait = i64::try_from(backoff(k, &NoJitter).as_micros()).unwrap();
        assert!(
            row.due_at >= t0 + wait && row.due_at <= t1 + wait,
            "lapse {k}: due {} us after t0, want {wait}",
            row.due_at - t0
        );
        due_now(&db.pool, id).await;
    }
    q.claim_batch(&mut batch).await.unwrap();
    assert_eq!(batch[0].attempts, MAX_ATTEMPTS - 1);
    lapse(&db.pool, id).await;
    q.claim_batch(&mut batch).await.unwrap();
    assert!(batch.is_empty());
    let row = must(&db.pool, id).await;
    assert_eq!((row.state.as_str(), row.attempts), ("DEAD", 10));
    assert_eq!(row.claim_until, None);
    assert_eq!(dead.get(), 1);
    due_now(&db.pool, id).await;
    q.claim_batch(&mut batch).await.unwrap();
    assert!(batch.is_empty(), "DEAD row handed out");
    assert_eq!(dead.get(), 1, "counted once");

    // Criterion 7: requeue, then the next claim hands it out with attempts 0.
    assert_eq!(q.requeue_dead(&[id]).await.unwrap(), [id]);
    q.claim_batch(&mut batch).await.unwrap();
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].attempts, 0);
    db.drop_schema().await;
}

/// Criterion 7: only the `DEAD` id changes (NEW, attempts 0, due now, no lease), ascending; `DONE`,
/// `CLAIMED` and unknown ids are left alone; a repeat changes nothing.
#[tokio::test]
async fn pg_requeue_dead_only_dead_rows() {
    let Some(db) = test_db("cr168_requeue").await else {
        return;
    };
    let store = db.store();
    let first = seed(&db.pool, "DEAD", -60 * SEC, None).await;
    let done = seed(&db.pool, "DONE", -60 * SEC, None).await;
    let claimed = seed(&db.pool, "CLAIMED", -60 * SEC, Some(30 * SEC)).await;
    let second = seed_kind(&db.pool, "reallot", "DEAD", -60 * SEC, None).await;
    set_attempts(&db.pool, first, 10).await;
    set_attempts(&db.pool, second, 10).await;
    let kept = [must(&db.pool, done).await, must(&db.pool, claimed).await];
    let unknown = OutboxId::new(999_999);

    let t0 = db_now(&db.pool).await;
    let got = store
        .requeue_dead(&[second, unknown, done, claimed, first])
        .await
        .unwrap();
    let t1 = db_now(&db.pool).await;
    assert_eq!(got, [first, second]);
    for id in [first, second] {
        let row = must(&db.pool, id).await;
        assert_eq!((row.state.as_str(), row.attempts), ("NEW", 0));
        assert_eq!(row.claim_until, None);
        assert!(row.due_at >= t0 && row.due_at <= t1, "{row:?}");
    }
    assert_eq!(
        [must(&db.pool, done).await, must(&db.pool, claimed).await],
        kept
    );
    assert!(
        store
            .requeue_dead(&[first, second])
            .await
            .unwrap()
            .is_empty()
    );
    assert!(store.requeue_dead(&[]).await.unwrap().is_empty());
    db.drop_schema().await;
}

/// Criterion 10: a scoped store expires only its own kinds' lapsed leases; another kind's expired
/// lease is not changed or row-locked. `requeue_dead` is not kind-scoped.
#[tokio::test]
async fn pg_scoped_expire_leases_leaves_other_kinds() {
    let Some(db) = test_db("cr168_scoped_expire").await else {
        return;
    };
    let wa = db.scoped(&["wa_reply", "wa_react", "wa_file"]);
    let foreign = seed_kind(&db.pool, "reallot", "CLAIMED", -10 * SEC, Some(-SEC)).await;
    let own = seed_kind(&db.pool, "wa_file", "CLAIMED", -10 * SEC, Some(-SEC)).await;
    let before = must(&db.pool, foreign).await;

    let mut out = Vec::new();
    wa.expire_leases(BATCH, &|_| None, &mut out).await.unwrap();
    assert_eq!(
        out,
        [DeadRow {
            id: own,
            kind: "wa_file",
            attempts: 1
        }]
    );
    assert_eq!(must(&db.pool, foreign).await, before);
    assert_eq!(xmax(&db.pool, foreign).await, "0");

    assert_eq!(wa.requeue_dead(&[own]).await.unwrap(), [own]);
    db.scoped(&["reallot"])
        .expire_leases(BATCH, &|_| Some(Duration::from_secs(1)), &mut out)
        .await
        .unwrap();
    let row = must(&db.pool, foreign).await;
    assert_eq!((row.state.as_str(), row.attempts), ("NEW", 1));
    db.drop_schema().await;
}
