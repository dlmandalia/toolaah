//! `Queue` and `Handoff::expire_held` running on the Postgres stores (queue/mod.rs, handoff/mod.rs).

use std::sync::Arc;
use std::time::Duration;

use toolaah_clock::{FakeClock, UtcTime};
use toolaah_outbox::handoff::Handoff;
use toolaah_outbox::pg::{PgHandoffStore, PgOutboxStore};
use toolaah_outbox::queue::{Jitter, MAX_ATTEMPTS, Queue};
use toolaah_ports::{MockLedger, Outbox, OutboxKind};
use toolaah_types::EventSeq;

use crate::{must, seed_held, test_db};

/// Mon 2026-11-30 00:00:00 IST (2026-11-29T18:30:00Z), unix seconds.
const MON_0000_IST: i64 = 1_795_977_000;
const MIN: i64 = 60 * 1_000_000;

struct NoJitter;

impl Jitter for NoJitter {
    fn sample(&self, _max: Duration) -> Duration {
        Duration::ZERO
    }
}

fn ist_mon(minutes: i64) -> i64 {
    MON_0000_IST * 1_000_000 + minutes * MIN
}

#[tokio::test]
async fn pg_queue_on_pg_enqueue_claim_complete_and_dead() {
    let Some(db) = test_db("queue_on_pg").await else {
        return;
    };
    let clock = Arc::new(FakeClock::new(UtcTime::from_unix_micros(
        MON_0000_IST * 1_000_000,
    )));
    let queue = Queue::new(
        Arc::new(PgOutboxStore::new(db.outbox_pool.clone())),
        clock,
        Arc::new(NoJitter),
    );

    let mut tx = db.tx().await;
    let id = queue
        .enqueue(
            &mut tx,
            OutboxKind::WaReply,
            "{\"text\":\"hi\"}".to_string(),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let mut batch = Vec::new();
    let next = queue.claim_batch(&mut batch).await.unwrap();
    assert_eq!(next, None);
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].id, id);
    assert_eq!(batch[0].kind, "wa_reply");
    assert_eq!(must(&db.pool, id).await.state, "CLAIMED");
    queue.complete(id).await.unwrap();
    assert_eq!(must(&db.pool, id).await.state, "DONE");

    let mut tx = db.tx().await;
    let doomed = queue
        .enqueue(&mut tx, OutboxKind::Digest, "{}".to_string())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    for n in 1..MAX_ATTEMPTS {
        queue.fail(doomed).await.unwrap();
        let row = must(&db.pool, doomed).await;
        assert_eq!(
            (row.state.as_str(), row.attempts),
            ("NEW", i32::try_from(n).unwrap())
        );
    }
    queue.fail(doomed).await.unwrap();
    let row = must(&db.pool, doomed).await;
    assert_eq!(row.state, "DEAD");
    assert_eq!(row.attempts, 10);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_expire_held_on_pg_expires_past_day_end_only() {
    let Some(db) = test_db("expire_held_on_pg").await else {
        return;
    };
    sqlx::query(
        "INSERT INTO setting (key, ver, value, set_by) \
         VALUES ('outbox.trading_day_end', 2, '\"17:30\"', 'test')",
    )
    .execute(&db.pool)
    .await
    .unwrap();
    // Held Mon 10:00 IST: day end Mon 17:30, passed at Mon 18:00.
    let old = seed_held(&db.pool, ist_mon(10 * 60)).await;
    // Held Mon 17:45 IST: day end Tue 17:30, not yet.
    let fresh = seed_held(&db.pool, ist_mon(17 * 60 + 45)).await;

    let mut ledger = MockLedger::new();
    ledger
        .expect_append()
        .times(1)
        .returning(|_, _| Ok(EventSeq::new(1)));
    let clock = Arc::new(FakeClock::new(UtcTime::from_unix_micros(ist_mon(18 * 60))));
    let handoff = Handoff::new(
        Arc::new(db.db()),
        Arc::new(PgHandoffStore::new()),
        Arc::new(ledger),
        clock,
    );
    assert_eq!(handoff.expire_held().await, Ok(1));
    assert_eq!(must(&db.pool, old).await.state, "HELD_EXPIRED");
    assert_eq!(must(&db.pool, fresh).await.state, "HELD_GATED");
    assert_eq!(
        must(&db.pool, fresh).await.held_at,
        Some(ist_mon(17 * 60 + 45))
    );
    db.drop_schema().await;
}
