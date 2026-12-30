//! U2.02 workers (04-lld/02-w2-core-bin §2, §4): restart supervision, sweeper, outbox, holding
//! (N1, contracts/sql/0020_outbox_holding_lock.sql), reallot, sse_hub, scheduler, ack_gate and the
//! ingest child supervisor. Queue-backed workers run on M21 `MemStore`; the N1 lock test runs on the
//! test database and prints `SKIP db` without one.
//!
//! CR-179 (D-659): the `cr179_*` cases run `reallot::pass` with a recording `Metrics` slot: the
//! real M12 `Reallot` over in-memory fakes writes one `reallot` row with t_commit..t_visible all
//! `Some` and non-decreasing (t_commit from a UI save in the process-wide stamp book), a failed
//! re-allot writes an `error` row with no t_visible, a bad payload writes none, and a `Metrics`
//! that answers `Err` or never answers leaves the pass and its outbox rows as they are.
//!
//! CR-185 (D-665): `cr185_reallot_wake_claims_with_no_recheck` runs `reallot::spawn_with` on a
//! `MemStore` queue: a row staged by the store alone is claimed after
//! `reallot::REALLOT_WAKE.notify_one()` with no clock advance.
//!
//! CR-189 (D-669): the `cr189_*` cases: a `VALIDATION` error from `reallot` (infeasible) completes
//! its rows after one call with no SSE publish and no claim after the backoff; every other error
//! leaves the row `NEW` for the M21 backoff and it is claimed again after it.
//! `cr189_reallot_state_pending_rule_in_both_readers` (test database, `SKIP db` without one): the
//! API trade reader, the M09 `Writer::read` and the M12 rule report the same derived
//! `reallot_state` for each set of `reallot` outbox rows.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); mock closures return it.
#![allow(clippy::result_large_err)]

mod common;

use std::collections::HashMap;
use std::io::BufRead;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use common::*;
use sqlx::{Connection, PgConnection, Row};
use toolaah_alloc::reallot::{ApplyOutcome, ReadSet, Reallot, ReallotStore, Snapshot};
use toolaah_clock::{Clock, FakeClock};
use toolaah_core_bin::app;
use toolaah_core_bin::state::{
    AckGate, AppState, BoxFut, Mode, Mon, SseHub, Standby, StateBuilder,
};
use toolaah_core_bin::workers::{self, ack_gate, holding, ingest, outbox, reallot, scheduler};
use toolaah_core_bin::workers::{sse_hub, sweeper};
use toolaah_metrics::metrics::STAMPS;
use toolaah_outbox::queue::{
    BACKOFF_CAP, ClaimedRow, Jitter, MemStore, OutboxStore, Queue, RowState, backoff,
};
use toolaah_ports::*;
use toolaah_types::{OutboxId, TradeId, Version};

// ---------------------------------------------------------------- helpers

struct NoJitter;

impl Jitter for NoJitter {
    fn sample(&self, _max: Duration) -> Duration {
        Duration::ZERO
    }
}

fn mem(clock: &Arc<FakeClock>) -> Arc<MemStore> {
    Arc::new(MemStore::new(clock.clone()))
}

fn queue(store: &Arc<MemStore>, clock: &Arc<FakeClock>) -> Arc<Queue> {
    Arc::new(Queue::new(store.clone(), clock.clone(), Arc::new(NoJitter)))
}

/// A `MockTx` whose commit succeeds, wrapped by `store` so staged rows publish on commit.
fn tx(store: &MemStore) -> Box<dyn Tx> {
    let mut inner = MockTx::new();
    inner.expect_commit().returning(|| Ok(()));
    store.begin(Box::new(inner))
}

async fn enqueue(store: &MemStore, q: &Queue, kind: OutboxKind, payload: &str) -> OutboxId {
    let mut t = tx(store);
    let id = q.enqueue(&mut t, kind, payload.to_string()).await.unwrap();
    t.commit().await.unwrap();
    id
}

fn row(store: &MemStore, id: OutboxId) -> toolaah_outbox::queue::Row {
    store
        .snapshot()
        .unwrap()
        .into_iter()
        .find(|r| r.id == id)
        .unwrap()
}

fn state_with(clock: Arc<FakeClock>, f: impl FnOnce(&mut StateBuilder)) -> AppState {
    let mut b = StateBuilder::new(clock, Arc::new(MockDb::new()), Arc::new(FakeMon::healthy()));
    f(&mut b);
    b.build(Mode::Test).unwrap()
}

/// `Deliver` that records `(kind, payload)` and fails while `fail` is set.
#[derive(Default)]
struct Recorder {
    seen: Mutex<Vec<(String, String)>>,
    fail: std::sync::atomic::AtomicBool,
}

impl outbox::Deliver for Recorder {
    fn deliver<'a>(&'a self, kind: &'a str, payload: &'a str) -> BoxFut<'a, ()> {
        self.seen
            .lock()
            .unwrap()
            .push((kind.to_string(), payload.to_string()));
        let fail = self.fail.load(Ordering::SeqCst);
        Box::pin(async move {
            if fail {
                Err(Error::new(ErrorCode::Internal, "delivery failed"))
            } else {
                Ok(())
            }
        })
    }
}

/// SSE hub stand-in that records publishes.
#[derive(Default)]
struct SseLog(Mutex<Vec<(String, String, String)>>);

impl SseHub for SseLog {
    fn publish(&self, topic: &str, event: &str, data: &str) {
        self.0
            .lock()
            .unwrap()
            .push((topic.into(), event.into(), data.into()));
    }
}

// ------------------------------------------------------- restart supervision

#[tokio::test]
async fn worker_panic_restart_backoff() {
    // The delay table: 1 s doubling, capped at 30 s.
    let secs: Vec<u64> = (1..=8)
        .map(|n| outbox::restart_delay(n).as_secs())
        .collect();
    assert_eq!(secs, [1, 2, 4, 8, 16, 30, 30, 30]);

    let clock = clock();
    let s = test_state(clock.clone());
    let _ = s.set_ack(Arc::new(OpenAck));
    set_inputs_good(&s, &clock);
    // The body panics on its first 4 starts, then ticks clean and idles.
    let starts = Arc::new(AtomicU32::new(0));
    let health: Arc<Mutex<Option<outbox::Health>>> = Arc::default();
    let handle = {
        let (starts, health, sd) = (starts.clone(), health.clone(), s.shutdown());
        outbox::supervise(&s, s.shutdown(), "panicky", move |h: outbox::Health| {
            let n = starts.fetch_add(1, Ordering::SeqCst) + 1;
            *health.lock().unwrap() = Some(h.clone());
            let sd = sd.clone();
            async move {
                if n <= 4 {
                    panic!("worker body panic {n}");
                }
                h.clean_tick();
                sd.wait().await;
            }
        })
    };
    let ready = |s: &AppState, c: &FakeClock| {
        s.ready.set_quorum_ok_at(c.monotonic());
        s.is_ready()
    };
    settle().await;
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert!(!ready(&s, &clock), "unhealthy after the panic");

    // Restarts after 1 s, 2 s, 4 s; never earlier.
    for (n, wait) in [(2, 1000u64), (3, 2000), (4, 4000)] {
        advance(
            &clock,
            Duration::from_millis(wait - 1),
            Duration::from_millis(wait - 1),
        )
        .await;
        assert_eq!(starts.load(Ordering::SeqCst), n - 1, "not before {wait} ms");
        assert!(!ready(&s, &clock));
        advance(&clock, Duration::from_millis(1), Duration::from_millis(1)).await;
        assert_eq!(
            starts.load(Ordering::SeqCst),
            n,
            "restart {n} after {wait} ms"
        );
    }
    // Fourth panic: next delay 8 s; the fifth start ticks clean.
    advance(&clock, Duration::from_secs(8), Duration::from_secs(8)).await;
    assert_eq!(starts.load(Ordering::SeqCst), 5);
    let h = health.lock().unwrap().clone().unwrap();
    assert!(h.is_healthy());
    assert!(ready(&s, &clock), "healthy after one clean tick");

    s.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .unwrap()
        .unwrap();
}

// ----------------------------------------------------------------- sweeper

#[tokio::test]
async fn sweeper_ticks_every_10s_skip() {
    let clock = clock();
    let calls = Arc::new(AtomicU32::new(0));
    let s = {
        let calls = calls.clone();
        state_with(clock.clone(), move |b| {
            let mut idem = MockIdem::new();
            idem.expect_sweep().returning(move || {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(0)
            });
            b.set_idem(Arc::new(idem));
        })
    };
    let handle = sweeper::spawn(&s, s.shutdown());
    settle().await;
    assert_eq!(calls.load(Ordering::SeqCst), 0, "no tick at start");
    for n in 1..=3 {
        clock.advance(Duration::from_secs(10));
        settle().await;
        assert_eq!(calls.load(Ordering::SeqCst), n);
    }
    // A late tick does not catch up: one 35 s jump is one sweep.
    clock.advance(Duration::from_secs(35));
    settle().await;
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    // The next deadline is the next 10 s boundary (70 s), not 65 + 10 s.
    clock.advance(Duration::from_secs(5));
    settle().await;
    assert_eq!(calls.load(Ordering::SeqCst), 5);

    s.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn sweeper_error_is_a_failed_tick() {
    let clock = clock();
    let calls = Arc::new(AtomicU32::new(0));
    let s = {
        let calls = calls.clone();
        state_with(clock.clone(), move |b| {
            let mut idem = MockIdem::new();
            idem.expect_sweep().returning(move || {
                calls.fetch_add(1, Ordering::SeqCst);
                Err(Error::new(ErrorCode::Internal, "lock timeout"))
            });
            b.set_idem(Arc::new(idem));
        })
    };
    let handle = sweeper::spawn(&s, s.shutdown());
    settle().await;
    for n in 1..=2 {
        clock.advance(Duration::from_secs(10));
        settle().await;
        assert_eq!(calls.load(Ordering::SeqCst), n);
    }
    s.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .unwrap()
        .unwrap();
}

// ------------------------------------------------------------------ outbox

#[tokio::test]
async fn outbox_backoff_and_dead() {
    // M21's table before jitter: 1, 2, 4 ... capped at 300 s.
    let table: Vec<u64> = (1..=12).map(|n| backoff(n, &NoJitter).as_secs()).collect();
    assert_eq!(table, [1, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300, 300]);
    assert_eq!(BACKOFF_CAP, Duration::from_secs(300));

    // The worker's jitter is deterministic and within the bound.
    let (a, b) = (outbox::SeqJitter::new(7), outbox::SeqJitter::new(7));
    let max = Duration::from_millis(1000);
    for _ in 0..16 {
        let (x, y) = (a.sample(max), b.sample(max));
        assert_eq!(x, y);
        assert!(x <= max);
    }

    let clock = clock();
    let s = test_state(clock.clone());
    let store = mem(&clock);
    let q = queue(&store, &clock);
    let deliver = Recorder::default();
    deliver.fail.store(true, Ordering::SeqCst);
    let id = enqueue(&store, &q, OutboxKind::Render, r#"{"doc":1}"#).await;
    let mut batch = Vec::new();
    // Failures 1..9 back off 1 s doubling (no jitter); the 10th is DEAD.
    for n in 1..=10u32 {
        let done = outbox::pass(&q, &deliver, &mut batch, &s.shutdown())
            .await
            .unwrap();
        assert_eq!(done, 1, "attempt {n} picked up");
        let r = row(&store, id);
        assert_eq!(r.attempts, n);
        if n < 10 {
            assert_eq!(r.state, RowState::New);
            let wait = r.due_at.unix_micros() - clock.now_utc().unix_micros();
            assert_eq!(wait, 1_000_000i64 << (n - 1), "backoff after failure {n}");
            clock.advance(Duration::from_micros(wait as u64));
        } else {
            assert_eq!(r.state, RowState::Dead, "DEAD on the 10th failure");
        }
    }
    assert_eq!(
        outbox::pass(&q, &deliver, &mut batch, &s.shutdown())
            .await
            .unwrap(),
        0
    );

    // A batch never exceeds 32.
    deliver.fail.store(false, Ordering::SeqCst);
    for i in 0..40 {
        enqueue(
            &store,
            &q,
            OutboxKind::SheetMirror,
            &format!(r#"{{"n":{i}}}"#),
        )
        .await;
    }
    let done = outbox::pass(&q, &deliver, &mut batch, &s.shutdown())
        .await
        .unwrap();
    assert_eq!(done, 32);
    assert!(batch.capacity() >= 32 && batch.len() <= 32);
    assert_eq!(
        outbox::pass(&q, &deliver, &mut batch, &s.shutdown())
            .await
            .unwrap(),
        8
    );
}

#[tokio::test]
async fn outbox_wakes_on_notify_and_due_at() {
    let clock = clock();
    let s = test_state(clock.clone());
    let store = mem(&clock);
    let q = queue(&store, &clock);
    let deliver = Arc::new(Recorder::default());
    let handle = outbox::spawn_with(&s, s.shutdown(), q.clone(), deliver.clone());
    settle().await;

    // NOTIFY: an enqueue wakes the worker with no clock movement.
    let a = enqueue(&store, &q, OutboxKind::SheetMirror, r#"{"a":1}"#).await;
    eventually(|| row(&store, a).state == RowState::Done).await;
    assert_eq!(deliver.seen.lock().unwrap().len(), 1);

    // due_at: a failed row comes back after its 1 s backoff with no NOTIFY.
    deliver.fail.store(true, Ordering::SeqCst);
    let b = enqueue(&store, &q, OutboxKind::Digest, r#"{"b":1}"#).await;
    eventually(|| row(&store, b).attempts == 1).await;
    deliver.fail.store(false, Ordering::SeqCst);
    settle().await;
    assert_eq!(row(&store, b).state, RowState::New);
    clock.advance(Duration::from_millis(999));
    settle().await;
    assert_eq!(row(&store, b).state, RowState::New, "not before due_at");
    clock.advance(Duration::from_millis(1));
    eventually(|| row(&store, b).state == RowState::Done).await;
    assert_eq!(deliver.seen.lock().unwrap().len(), 3);

    // Kinds owned elsewhere are not delivered here.
    assert!(!outbox::KINDS.contains(&"holding"));
    assert!(!outbox::KINDS.contains(&"reallot"));
    assert!(!outbox::KINDS.iter().any(|k| k.starts_with("wa_")));

    s.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn outbox_routes_sheet_mirror_to_port() {
    let clock = clock();
    let s = state_with(clock.clone(), |b| {
        let mut sheet = MockSheet::new();
        sheet
            .expect_mirror()
            .withf(|p| p == r#"{"row":1}"#)
            .times(1)
            .returning(|_| Ok(()));
        b.set_sheet(Arc::new(sheet));
    });
    let d = outbox::PortDelivery::new(s.ports.clone());
    use outbox::Deliver;
    d.deliver("sheet_mirror", r#"{"row":1}"#).await.unwrap();
    let e = d.deliver("render", "{}").await.unwrap_err();
    assert_eq!(e.code, ErrorCode::Internal);
}

// ----------------------------------------------------------------- holding

/// In-memory N1 store: holding rows live in `MemStore`, claims in a map.
struct MemHolding {
    store: Arc<MemStore>,
    claims: Arc<Mutex<HashMap<String, String>>>,
    clock: Arc<FakeClock>,
}

struct MemHoldingTx {
    store: Arc<MemStore>,
    claims: Arc<Mutex<HashMap<String, String>>>,
    tx: Box<dyn Tx>,
}

impl holding::HoldingStore for MemHolding {
    fn due(&self, limit: usize) -> BoxFut<'_, holding::Due> {
        let now = self.clock.now_utc();
        let rows = self.store.snapshot();
        Box::pin(async move {
            let rows = rows?;
            let open: Vec<_> = rows
                .iter()
                .filter(|r| r.kind == "holding" && r.state == RowState::New)
                .collect();
            Ok(holding::Due {
                ids: open
                    .iter()
                    .filter(|r| r.due_at <= now)
                    .take(limit)
                    .map(|r| r.id)
                    .collect(),
                next: open.iter().map(|r| r.due_at).filter(|d| *d > now).min(),
            })
        })
    }

    fn begin(&self) -> BoxFut<'_, Box<dyn holding::HoldingTx>> {
        let t: Box<dyn holding::HoldingTx> = Box::new(MemHoldingTx {
            store: self.store.clone(),
            claims: self.claims.clone(),
            tx: tx(&self.store),
        });
        Box::pin(async move { Ok(t) })
    }
}

impl holding::HoldingTx for MemHoldingTx {
    fn read_unlocked(&mut self, id: OutboxId) -> BoxFut<'_, Option<holding::HoldingRow>> {
        let r = self
            .store
            .snapshot()
            .unwrap()
            .into_iter()
            .find(|r| r.id == id);
        Box::pin(async move {
            Ok(r.map(|r| {
                let v: serde_json::Value = serde_json::from_str(&r.payload).unwrap();
                holding::HoldingRow {
                    id: r.id,
                    claim_key: v["claim_key"].as_str().unwrap().to_string(),
                    payload: r.payload,
                }
            }))
        })
    }

    fn claim_for_share<'a>(&'a mut self, key: &'a str) -> BoxFut<'a, Option<String>> {
        let st = self.claims.lock().unwrap().get(key).cloned();
        Box::pin(async move { Ok(st) })
    }

    fn lock_new(&mut self, id: OutboxId) -> BoxFut<'_, bool> {
        let new = self
            .store
            .snapshot()
            .unwrap()
            .iter()
            .any(|r| r.id == id && r.state == RowState::New);
        Box::pin(async move { Ok(new) })
    }

    fn outbox_tx(&mut self) -> &mut Box<dyn Tx> {
        &mut self.tx
    }

    fn commit(self: Box<Self>) -> BoxFut<'static, ()> {
        Box::pin(async move { self.tx.commit().await })
    }
}

fn replies(store: &MemStore) -> usize {
    store
        .snapshot()
        .unwrap()
        .iter()
        .filter(|r| r.kind == "wa_reply")
        .count()
}

/// AT-FR-11-a: the 45 s holding reply goes out once, and only while the claim is IN_PROGRESS.
#[tokio::test]
async fn at_fr_11_a() {
    let clock = clock();
    let store = mem(&clock);
    let q = queue(&store, &clock);
    let claims: Arc<Mutex<HashMap<String, String>>> = Arc::default();
    claims
        .lock()
        .unwrap()
        .insert("k1".into(), "IN_PROGRESS".into());
    claims.lock().unwrap().insert("k2".into(), "DONE".into());
    let seam = MemHolding {
        store: store.clone(),
        claims: claims.clone(),
        clock: clock.clone(),
    };
    let mut t = tx(&store);
    let busy = q
        .enqueue_holding(
            &mut t,
            r#"{"claim_key":"k1","text":"working on it"}"#.into(),
            Duration::ZERO,
        )
        .await
        .unwrap();
    let done = q
        .enqueue_holding(
            &mut t,
            r#"{"claim_key":"k2","text":"working on it"}"#.into(),
            Duration::ZERO,
        )
        .await
        .unwrap();
    t.commit().await.unwrap();

    // Not due before 45 s.
    let p = holding::pass(&seam, &q).await.unwrap();
    assert_eq!((p.sent, p.left), (0, 0));
    clock.advance(Duration::from_secs(45));

    let p = holding::pass(&seam, &q).await.unwrap();
    assert_eq!(p.sent, 1, "IN_PROGRESS: exactly one holding reply");
    assert_eq!(p.left, 1, "DONE: sends nothing");
    assert_eq!(replies(&store), 1);
    assert_eq!(row(&store, busy).state, RowState::Done);
    assert_eq!(
        row(&store, done).state,
        RowState::New,
        "left for the save txn (F19)"
    );

    let p = holding::pass(&seam, &q).await.unwrap();
    assert_eq!(p.sent, 0, "a second pass sends nothing more");
    assert_eq!(replies(&store), 1);
}

/// Test-only Postgres N1 store running `holding.rs`'s statements; the M21 writes go to `MemStore`
/// because the Postgres `OutboxStore` belongs to U2.00.
struct PgHolding {
    db: TestDb,
    store: Arc<MemStore>,
}

struct PgHoldingTx {
    conn: PgConnection,
    tx: Box<dyn Tx>,
}

fn pg(e: sqlx::Error) -> Error {
    Error::new(ErrorCode::Internal, e.to_string())
}

impl holding::HoldingStore for PgHolding {
    fn due(&self, _limit: usize) -> BoxFut<'_, holding::Due> {
        Box::pin(async { Ok(holding::Due::default()) })
    }

    fn begin(&self) -> BoxFut<'_, Box<dyn holding::HoldingTx>> {
        Box::pin(async move {
            let mut conn = self.db.connect().await;
            sqlx::raw_sql("BEGIN")
                .execute(&mut conn)
                .await
                .map_err(pg)?;
            sqlx::raw_sql(holding::LOCK_TIMEOUT_SQL)
                .execute(&mut conn)
                .await
                .map_err(pg)?;
            let t: Box<dyn holding::HoldingTx> = Box::new(PgHoldingTx {
                conn,
                tx: tx(&self.store),
            });
            Ok(t)
        })
    }
}

impl holding::HoldingTx for PgHoldingTx {
    fn read_unlocked(&mut self, id: OutboxId) -> BoxFut<'_, Option<holding::HoldingRow>> {
        Box::pin(async move {
            let r = sqlx::query(holding::READ_SQL)
                .bind(id.get())
                .fetch_optional(&mut self.conn)
                .await
                .map_err(pg)?;
            Ok(r.map(|r| holding::HoldingRow {
                id,
                claim_key: r.get(0),
                payload: r.get(1),
            }))
        })
    }

    fn claim_for_share<'a>(&'a mut self, key: &'a str) -> BoxFut<'a, Option<String>> {
        Box::pin(async move {
            let r = sqlx::query(holding::CLAIM_SQL)
                .bind(key)
                .fetch_optional(&mut self.conn)
                .await
                .map_err(pg)?;
            Ok(r.map(|r| r.get(0)))
        })
    }

    fn lock_new(&mut self, id: OutboxId) -> BoxFut<'_, bool> {
        Box::pin(async move {
            let r = sqlx::query(holding::LOCK_SQL)
                .bind(id.get())
                .fetch_optional(&mut self.conn)
                .await
                .map_err(pg)?;
            Ok(r.is_some())
        })
    }

    fn outbox_tx(&mut self) -> &mut Box<dyn Tx> {
        &mut self.tx
    }

    fn commit(mut self: Box<Self>) -> BoxFut<'static, ()> {
        Box::pin(async move {
            sqlx::raw_sql("COMMIT")
                .execute(&mut self.conn)
                .await
                .map_err(pg)?;
            self.tx.commit().await
        })
    }
}

/// N1 (contracts/sql/0020): while the step waits on `msg_claim`, it holds no outbox row lock; once
/// the claim turns DONE it sends nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn holding_lock_order_n1() {
    let Some(db) = test_db(
        "holding_n1",
        &[
            "0011_msg_claim.sql",
            "0012_outbox.sql",
            "0020_outbox_holding_lock.sql",
        ],
    )
    .await
    else {
        require_pg::skip("SKIP db: no test database");
        return;
    };
    let mut c = db.connect().await;
    sqlx::raw_sql(
        "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) \
         VALUES ('k', 'IN_PROGRESS', 1, 1, now() + interval '60 s')",
    )
    .execute(&mut c)
    .await
    .unwrap();
    let id: i64 = sqlx::query(
        "INSERT INTO outbox (kind, payload) VALUES ('holding', '{\"claim_key\":\"k\"}') RETURNING id",
    )
    .fetch_one(&mut c)
    .await
    .unwrap()
    .get(0);

    // Session A holds the claim row FOR UPDATE.
    let mut a = db.connect().await;
    sqlx::raw_sql("BEGIN; SELECT 1 FROM msg_claim WHERE key = 'k' FOR UPDATE")
        .execute(&mut a)
        .await
        .unwrap();

    let clock = clock();
    let store = mem(&clock);
    let q = queue(&store, &clock);
    let seam = PgHolding {
        db: db.clone(),
        store: store.clone(),
    };
    let step = tokio::spawn(async move { holding::step(&seam, &q, OutboxId::new(id)).await });

    // Wait (bounded) until the step is blocked on the claim lock.
    tokio::time::timeout(Duration::from_millis(800), async {
        loop {
            let waiting: i64 = sqlx::query(
                "SELECT count(*) FROM pg_stat_activity WHERE wait_event_type = 'Lock' \
                 AND query LIKE '%FROM msg_claim%'",
            )
            .fetch_one(&mut c)
            .await
            .unwrap()
            .get(0);
            if waiting > 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("holding step never blocked on msg_claim");

    // Session B: the outbox row is not locked while the step waits on msg_claim.
    let mut b = db.connect().await;
    let mut btx = b.begin().await.unwrap();
    let got: i64 = sqlx::query("SELECT id FROM outbox WHERE id = $1 FOR UPDATE NOWAIT")
        .bind(id)
        .fetch_one(&mut *btx)
        .await
        .unwrap()
        .get(0);
    assert_eq!(got, id);
    btx.rollback().await.unwrap();

    // A finishes the claim as DONE; the step then sends nothing.
    sqlx::raw_sql("UPDATE msg_claim SET state = 'DONE' WHERE key = 'k'; COMMIT")
        .execute(&mut a)
        .await
        .unwrap();
    let out = tokio::time::timeout(Duration::from_secs(5), step)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(out, holding::Step::Left);
    assert_eq!(replies(&store), 0);
    let state: String = sqlx::query("SELECT state FROM outbox WHERE id = $1")
        .bind(id)
        .fetch_one(&mut c)
        .await
        .unwrap()
        .get(0);
    assert_eq!(state, "NEW", "left for the save txn (F19)");

    drop((a, b, c));
    db.drop_schema().await;
}

// ----------------------------------------------------------------- reallot

/// AT-FR-22-a: re-allot coalesces per trade (latest version wins) and publishes once per trade.
#[tokio::test]
async fn at_fr_22_a() {
    let clock = clock();
    let calls: Arc<Mutex<Vec<(i64, i32)>>> = Arc::default();
    let s = {
        let calls = calls.clone();
        state_with(clock.clone(), move |b| {
            let mut alloc = MockAllocService::new();
            alloc.expect_reallot().returning(move |t, v| {
                calls.lock().unwrap().push((t.get(), v.get()));
                Ok(())
            });
            b.set_alloc_service(Arc::new(alloc));
        })
    };
    let sse = Arc::new(SseLog::default());
    assert!(s.set_sse(sse.clone()));
    let store = mem(&clock);
    let q = queue(&store, &clock);
    let mut ids = Vec::new();
    for v in [1, 3, 2] {
        let p = format!(r#"{{"trade_id":7,"version":{v}}}"#);
        ids.push(enqueue(&store, &q, OutboxKind::Reallot, &p).await);
    }
    let mut batch: Vec<ClaimedRow> = Vec::new();
    let n = reallot::pass(&s, &q, &mut batch).await.unwrap();
    assert_eq!(n, 3);
    assert_eq!(*calls.lock().unwrap(), [(7, 3)], "one call, latest version");
    assert_eq!(sse.0.lock().unwrap().len(), 1, "one publish");
    for id in &ids {
        assert_eq!(row(&store, *id).state, RowState::Done);
    }

    // Two trades: one call each.
    calls.lock().unwrap().clear();
    sse.0.lock().unwrap().clear();
    for (t, v) in [(8, 1), (9, 4), (8, 2)] {
        let p = format!(r#"{{"trade_id":{t},"version":{v}}}"#);
        enqueue(&store, &q, OutboxKind::Reallot, &p).await;
    }
    reallot::pass(&s, &q, &mut batch).await.unwrap();
    let mut got = calls.lock().unwrap().clone();
    got.sort();
    assert_eq!(got, [(8, 2), (9, 4)]);
    assert_eq!(sse.0.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn reallot_busy_solver_leaves_rows() {
    let clock = clock();
    let s = state_with(clock.clone(), |b| {
        let mut alloc = MockAllocService::new();
        alloc.expect_reallot().never();
        b.set_alloc_service(Arc::new(alloc));
    });
    let store = mem(&clock);
    let q = queue(&store, &clock);
    let id = enqueue(
        &store,
        &q,
        OutboxKind::Reallot,
        r#"{"trade_id":1,"version":1}"#,
    )
    .await;
    let held = s.cpu.solver.try_acquire().unwrap();
    let mut batch = Vec::new();
    let s2 = s.clone();
    let q2 = q.clone();
    let run = tokio::spawn(async move { reallot::pass(&s2, &q2, &mut batch).await });
    settle().await;
    advance(&clock, reallot::SOLVER_WAIT, Duration::from_millis(500)).await;
    tokio::time::timeout(Duration::from_secs(2), run)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    drop(held);
    let r = row(&store, id);
    assert_eq!(r.state, RowState::New, "left for retry");
    assert_eq!(r.attempts, 1);
}

/// CR-185: a `reallot` row staged without the queue's own wake waits in an idle worker until
/// `REALLOT_WAKE.notify_one()`, which gets it claimed with the clock not advanced (no recheck).
#[tokio::test]
async fn cr185_reallot_wake_claims_with_no_recheck() {
    let clock = clock();
    let calls: Arc<Mutex<Vec<(i64, i32)>>> = Arc::default();
    let s = {
        let calls = calls.clone();
        state_with(clock.clone(), move |b| {
            let mut alloc = MockAllocService::new();
            alloc.expect_reallot().returning(move |t, v| {
                calls.lock().unwrap().push((t.get(), v.get()));
                Ok(())
            });
            b.set_alloc_service(Arc::new(alloc));
        })
    };
    let store = mem(&clock);
    let q = queue(&store, &clock);
    let handle = reallot::spawn_with(&s, s.shutdown(), q.clone());
    settle().await;

    // Staged by the store alone, as a save txn's SQL insert is: the queue's wake is not signalled.
    let mut t = tx(&store);
    let id = store
        .insert(
            &mut t,
            "reallot",
            r#"{"trade_id":5,"version":2}"#.into(),
            Duration::ZERO,
        )
        .await
        .unwrap();
    t.commit().await.unwrap();
    settle().await;
    assert_eq!(row(&store, id).state, RowState::New, "idle until a wake");

    reallot::REALLOT_WAKE.notify_one();
    eventually(|| row(&store, id).state == RowState::Done).await;
    assert_eq!(*calls.lock().unwrap(), [(5, 2)]);

    s.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .unwrap()
        .unwrap();
}

// ------------------------------------------------- CR-179 re-allot latency row

/// What a [`RecMetrics`] answers `latency` with.
#[derive(Clone, Copy, PartialEq)]
enum MetricsMode {
    Ok,
    Err,
    Never,
}

/// `Metrics` that records each latency row, then answers per its mode.
struct RecMetrics {
    mode: MetricsMode,
    rows: Mutex<Vec<LatencyRow>>,
}

impl RecMetrics {
    fn new(mode: MetricsMode) -> Arc<RecMetrics> {
        Arc::new(RecMetrics {
            mode,
            rows: Mutex::new(Vec::new()),
        })
    }
}

#[async_trait]
impl Metrics for RecMetrics {
    async fn latency(&self, row: LatencyRow) -> Result<(), Error> {
        self.rows.lock().unwrap().push(row);
        match self.mode {
            MetricsMode::Ok => Ok(()),
            MetricsMode::Err => Err(Error::new(ErrorCode::QuorumLost, "metrics down")),
            MetricsMode::Never => std::future::pending().await,
        }
    }

    async fn rss(&self, _process: String, _rss_bytes: i64) -> Result<(), Error> {
        Ok(())
    }

    async fn ai_cost(&self, _row: AiAttemptRow) -> Result<(), Error> {
        Ok(())
    }
}

/// Lets detached row tasks run; the rows `m` has after that.
async fn drained(m: &RecMetrics) -> Vec<LatencyRow> {
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
    m.rows.lock().unwrap().clone()
}

/// Each M12 store call and the solve take this long on the test clock.
const M12_STEP: Duration = Duration::from_millis(20);

/// An M12 store with a `PENDING` trade at `version`; `apply` commits.
struct M12Store {
    clock: FakeClock,
    version: Version,
}

impl ReallotStore for M12Store {
    async fn snapshot(&self, _trade_id: TradeId) -> Result<Snapshot, Error> {
        self.clock.advance(M12_STEP);
        Ok(Snapshot {
            input: SolveInput::default(),
            version: self.version,
            state: ReallotState::Pending,
            read_set: ReadSet::default(),
            bar_cap: None,
            sale_promised_date: None,
        })
    }

    async fn apply(
        &self,
        _trade_id: TradeId,
        _version: Version,
        _read_set: &ReadSet,
        _plan: &Plan,
    ) -> Result<ApplyOutcome, Error> {
        self.clock.advance(M12_STEP);
        Ok(ApplyOutcome::Applied)
    }
}

struct M12Engine(FakeClock);

impl AllocEngine for M12Engine {
    fn solve(&self, _input: &SolveInput) -> Result<Plan, SolveErr> {
        self.0.advance(M12_STEP);
        Ok(Plan::default())
    }
}

/// `AllocService` whose `reallot` is the real M12 `Reallot` over the fakes above.
struct M12Alloc(Reallot<M12Store, M12Engine, FakeClock>);

#[async_trait]
impl AllocService for M12Alloc {
    async fn commit(&self, _ctx: &WriteCtx, _run: AllotRun) -> Result<Plan, Error> {
        Err(Error::new(ErrorCode::Internal, "not in this test"))
    }

    async fn reallot(&self, trade_id: TradeId, version: Version) -> Result<(), Error> {
        self.0.reallot(trade_id, version).await
    }

    async fn path_b(&self, _ctx: &WriteCtx, _xlsx: Vec<u8>) -> Result<Plan, Error> {
        Err(Error::new(ErrorCode::Internal, "not in this test"))
    }
}

/// A state whose `AllocService` is [`M12Alloc`] for a trade at `version`, `metrics` its slot.
fn m12_state(clock: &Arc<FakeClock>, version: i32, metrics: &Arc<RecMetrics>) -> AppState {
    let fake = (**clock).clone();
    let alloc = M12Alloc(Reallot::new(
        M12Store {
            clock: fake.clone(),
            version: Version::new(version),
        },
        M12Engine(fake.clone()),
        fake,
    ));
    let metrics = metrics.clone();
    state_with(clock.clone(), move |b| {
        b.set_alloc_service(Arc::new(alloc));
        b.set_metrics(metrics);
    })
}

fn micros(d: Duration) -> Option<i64> {
    Some(d.as_micros() as i64)
}

/// CR-179: after a UI save of trade 179001 v5 (its t_commit in the book), one re-allot pass writes
/// one `reallot` row with t_commit <= t_pickup <= t_solve0 <= t_solve1 <= t_alloc_commit <=
/// t_visible, all `Some`, `outcome` `ok`.
#[tokio::test]
async fn cr179_reallot_writes_one_ordered_row() {
    let clock = clock();
    let metrics = RecMetrics::new(MetricsMode::Ok);
    let s = m12_state(&clock, 5, &metrics);
    let sse = Arc::new(SseLog::default());
    assert!(s.set_sse(sse.clone()));
    let store = mem(&clock);
    let q = queue(&store, &clock);
    let saved_at = clock.monotonic();
    STAMPS.saved(TradeId::new(179_001), Version::new(5), saved_at);
    clock.advance(Duration::from_millis(10));
    for v in [4, 5] {
        let p = format!(r#"{{"trade_id":179001,"version":{v}}}"#);
        enqueue(&store, &q, OutboxKind::Reallot, &p).await;
    }
    let bad = enqueue(&store, &q, OutboxKind::Reallot, r#"{"nope":1}"#).await;
    let pickup = clock.monotonic().as_duration();
    let mut batch = Vec::new();
    assert_eq!(reallot::pass(&s, &q, &mut batch).await.unwrap(), 3);
    assert_eq!(sse.0.lock().unwrap().len(), 1);
    let rows = drained(&metrics).await;
    assert_eq!(
        rows.len(),
        1,
        "one row per coalesced trade, none for the bad row"
    );
    let lat = &rows[0];
    assert_eq!((lat.path.as_str(), lat.outcome.as_str()), ("reallot", "ok"));
    let points = [
        lat.t_commit,
        lat.t_pickup,
        lat.t_solve0,
        lat.t_solve1,
        lat.t_alloc_commit,
        lat.t_visible,
    ];
    assert!(
        points.iter().all(Option::is_some),
        "all six points: {lat:?}"
    );
    assert!(points.windows(2).all(|w| w[0] <= w[1]), "in order: {lat:?}");
    assert_eq!(lat.t_commit, micros(saved_at.as_duration()));
    assert_eq!(lat.t_pickup, micros(pickup));
    // snapshot +20 ms, solve 20 ms, apply +20 ms.
    assert_eq!(lat.t_solve0, micros(pickup + M12_STEP));
    assert_eq!(lat.t_solve1, micros(pickup + M12_STEP * 2));
    assert_eq!(lat.t_alloc_commit, micros(pickup + M12_STEP * 3));
    assert_eq!((lat.t0, lat.t2, lat.t7), (None, None, None));
    assert_eq!(
        row(&store, bad).state,
        RowState::New,
        "the bad row failed as before"
    );
    assert_eq!(
        STAMPS.take_commit(TradeId::new(179_001), Version::new(5), clock.monotonic()),
        None,
        "the commit was taken"
    );

    // The same version again: the M12 version gate is Ok with no solve.
    enqueue(
        &store,
        &q,
        OutboxKind::Reallot,
        r#"{"trade_id":179001,"version":4}"#,
    )
    .await;
    reallot::pass(&s, &q, &mut batch).await.unwrap();
    let rows = drained(&metrics).await;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].outcome, "noop");
    assert_eq!(rows[1].t_commit, None, "no save in the book");
    assert_eq!((rows[1].t_solve0, rows[1].t_alloc_commit), (None, None));
    assert!(rows[1].t_visible.is_some());
}

/// CR-179: a failed re-allot writes an `error` row with the points reached and no t_visible.
#[tokio::test]
async fn cr179_failed_reallot_writes_an_error_row() {
    let clock = clock();
    let metrics = RecMetrics::new(MetricsMode::Ok);
    let s = {
        let metrics = metrics.clone();
        state_with(clock.clone(), move |b| {
            let mut alloc = MockAllocService::new();
            alloc
                .expect_reallot()
                .returning(|_, _| Err(Error::new(ErrorCode::VersionStale, "stale")));
            b.set_alloc_service(Arc::new(alloc));
            b.set_metrics(metrics);
        })
    };
    let store = mem(&clock);
    let q = queue(&store, &clock);
    STAMPS.saved(TradeId::new(179_002), Version::new(1), clock.monotonic());
    let id = enqueue(
        &store,
        &q,
        OutboxKind::Reallot,
        r#"{"trade_id":179002,"version":1}"#,
    )
    .await;
    let mut batch = Vec::new();
    reallot::pass(&s, &q, &mut batch).await.unwrap();
    let rows = drained(&metrics).await;
    assert_eq!(rows.len(), 1);
    let lat = &rows[0];
    assert_eq!(
        (lat.path.as_str(), lat.outcome.as_str()),
        ("reallot", "error")
    );
    assert!(lat.t_commit.is_some() && lat.t_pickup.is_some());
    assert_eq!(
        (lat.t_solve0, lat.t_alloc_commit, lat.t_visible),
        (None, None, None)
    );
    assert_eq!(row(&store, id).state, RowState::New, "failed for retry");

    // No AllocService at all is an `error` row too.
    let bare = state_with(clock.clone(), {
        let metrics = metrics.clone();
        move |b| {
            b.set_metrics(metrics);
        }
    });
    enqueue(
        &store,
        &q,
        OutboxKind::Reallot,
        r#"{"trade_id":179003,"version":1}"#,
    )
    .await;
    advance(&clock, Duration::from_secs(120), Duration::from_secs(30)).await;
    reallot::pass(&bare, &q, &mut batch).await.unwrap();
    let rows = drained(&metrics).await;
    assert!(rows.len() >= 2);
    assert!(
        rows[1..]
            .iter()
            .all(|r| r.outcome == "error" && r.t_visible.is_none())
    );
}

/// CR-179 failure rule: a `Metrics` that answers `Err`, or never answers, leaves the pass and its
/// outbox rows as they are, within 1 s of test time.
#[tokio::test]
async fn cr179_metrics_err_or_stall_never_holds_the_pass() {
    for mode in [MetricsMode::Err, MetricsMode::Never] {
        let clock = clock();
        let metrics = RecMetrics::new(mode);
        let s = m12_state(&clock, 2, &metrics);
        let store = mem(&clock);
        let q = queue(&store, &clock);
        let id = enqueue(
            &store,
            &q,
            OutboxKind::Reallot,
            r#"{"trade_id":179004,"version":2}"#,
        )
        .await;
        let mut batch = Vec::new();
        let n = tokio::time::timeout(Duration::from_secs(1), reallot::pass(&s, &q, &mut batch))
            .await
            .expect("the pass returns within 1 s")
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(
            row(&store, id).state,
            RowState::Done,
            "the row is completed"
        );
        assert_eq!(drained(&metrics).await.len(), 1, "the row was tried once");
    }
}

// ---------------------------------------------- CR-189 infeasible re-allot

/// Error codes that keep the M21 retry: every code but `VALIDATION`.
const RETRY_CODES: [ErrorCode; 8] = [
    ErrorCode::Internal,
    ErrorCode::Busy,
    ErrorCode::VersionStale,
    ErrorCode::Deadline,
    ErrorCode::BarAllocated,
    ErrorCode::ReleasedLocked,
    ErrorCode::RetryExhausted,
    ErrorCode::NotFound,
];

#[test]
fn cr189_reallot_retryable_is_false_only_for_validation() {
    let infeasible = Error::new(
        ErrorCode::Validation,
        "re-allot infeasible: no plan satisfies the pins and quantities",
    );
    assert!(!reallot::retryable(&infeasible));
    for code in RETRY_CODES {
        assert!(reallot::retryable(&Error::new(code, "x")), "{code}");
    }
}

/// CR-189: a `VALIDATION` error from `reallot` (an infeasible re-allot) completes every coalesced
/// row after one call, publishes no SSE event and writes one `error` latency row; the rows are
/// not claimed again after the backoff.
#[tokio::test]
async fn cr189_validation_reallot_completes_once() {
    let clock = clock();
    let metrics = RecMetrics::new(MetricsMode::Ok);
    let s = {
        let metrics = metrics.clone();
        state_with(clock.clone(), move |b| {
            let mut alloc = MockAllocService::new();
            alloc.expect_reallot().times(1).returning(|_, _| {
                Err(Error::new(
                    ErrorCode::Validation,
                    "re-allot infeasible: no plan satisfies the pins and quantities",
                ))
            });
            b.set_alloc_service(Arc::new(alloc));
            b.set_metrics(metrics);
        })
    };
    let sse = Arc::new(SseLog::default());
    assert!(s.set_sse(sse.clone()));
    let store = mem(&clock);
    let q = queue(&store, &clock);
    let mut ids = Vec::new();
    for v in [1, 2] {
        let p = format!(r#"{{"trade_id":189001,"version":{v}}}"#);
        ids.push(enqueue(&store, &q, OutboxKind::Reallot, &p).await);
    }
    let mut batch = Vec::new();
    assert_eq!(reallot::pass(&s, &q, &mut batch).await.unwrap(), 2);
    for id in &ids {
        let r = row(&store, *id);
        assert_eq!(
            (r.state, r.attempts),
            (RowState::Done, 0),
            "completed, not failed"
        );
    }
    assert!(sse.0.lock().unwrap().is_empty(), "no SSE publish");
    let rows = drained(&metrics).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].outcome, "error");
    assert_eq!(rows[0].t_visible, None);

    advance(&clock, Duration::from_secs(120), Duration::from_secs(1)).await;
    assert_eq!(
        reallot::pass(&s, &q, &mut batch).await.unwrap(),
        0,
        "no row comes back after the backoff"
    );
}

/// CR-189: any other error from `reallot`, and no `AllocService` at all, leaves the row `NEW`
/// for the M21 backoff, and it is claimed again once the backoff has passed.
#[tokio::test]
async fn cr189_other_reallot_errors_retry_after_backoff() {
    for code in RETRY_CODES {
        let clock = clock();
        let s = state_with(clock.clone(), move |b| {
            let mut alloc = MockAllocService::new();
            alloc
                .expect_reallot()
                .times(2)
                .returning(move |_, _| Err(Error::new(code, "retry me")));
            b.set_alloc_service(Arc::new(alloc));
        });
        let sse = Arc::new(SseLog::default());
        assert!(s.set_sse(sse.clone()));
        let store = mem(&clock);
        let q = queue(&store, &clock);
        let id = enqueue(
            &store,
            &q,
            OutboxKind::Reallot,
            r#"{"trade_id":189002,"version":1}"#,
        )
        .await;
        let mut batch = Vec::new();
        assert_eq!(reallot::pass(&s, &q, &mut batch).await.unwrap(), 1);
        let r = row(&store, id);
        assert_eq!((r.state, r.attempts), (RowState::New, 1), "{code}: failed");
        assert_eq!(
            reallot::pass(&s, &q, &mut batch).await.unwrap(),
            0,
            "{code}"
        );
        advance(
            &clock,
            backoff(1, &NoJitter) + Duration::from_millis(1),
            Duration::from_millis(100),
        )
        .await;
        assert_eq!(
            reallot::pass(&s, &q, &mut batch).await.unwrap(),
            1,
            "{code}: claimed again after the backoff"
        );
        assert_eq!(row(&store, id).attempts, 2, "{code}");
        assert!(sse.0.lock().unwrap().is_empty(), "{code}: no SSE publish");
    }

    // No AllocService (INTERNAL "not wired") keeps the retry too.
    let clock = clock();
    let bare = state_with(clock.clone(), |_| {});
    let store = mem(&clock);
    let q = queue(&store, &clock);
    let id = enqueue(
        &store,
        &q,
        OutboxKind::Reallot,
        r#"{"trade_id":189003,"version":1}"#,
    )
    .await;
    let mut batch = Vec::new();
    reallot::pass(&bare, &q, &mut batch).await.unwrap();
    let r = row(&store, id);
    assert_eq!((r.state, r.attempts), (RowState::New, 1));
}

/// CR-189 (D-669): `GET /v1/trades/{id}` (`PgTradeReader`), the M09 `Writer::read` (through
/// `PgTotalMoreStore::read`) and the M12 rule `toolaah_alloc::pg::reallot_state` give the same
/// derived `reallot_state` for each set of `reallot` outbox rows of a version-2 trade: `PENDING`
/// for a `NEW` or `CLAIMED` row at or above the version, else `DONE`. The rows are due, and
/// claimed, in 2999, so the app's own `reallot` worker never takes them.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cr189_reallot_state_pending_rule_in_both_readers() {
    use toolaah_trade::pg::PgTrade;
    use toolaah_trade::total_more::TotalMoreStore;

    let Some(db) = full_db("cr189_state").await else {
        return;
    };
    let mut c = db.connect().await;
    sqlx::raw_sql(
        "INSERT INTO legal_entity (name, gstin) VALUES ('Co', '27AAAAA0000A1Z5');
         INSERT INTO party (code, display_name, legal_entity_id, tds_rate_bp) \
         VALUES ('p1', 'P1', 1, 25);",
    )
    .execute(&mut c)
    .await
    .unwrap();
    let app = pg_app(&db, 1).await;
    let pool = sqlx::postgres::PgPoolOptions::new().connect_lazy_with(db.opts.clone());
    let trades = PgTrade::new(
        pool.clone(),
        Arc::new(SeqLedger::default()),
        Arc::new(MockIdem::new()),
        clock(),
    );
    let store = trades.total_more_store(&WriteCtx::new(Source::Ui, "ui"));

    // (label, `reallot` rows as (state, payload version), the expected `reallot_state`)
    type Case = (&'static str, &'static [(&'static str, i32)], &'static str);
    let cases: [Case; 7] = [
        ("no row", &[], "DONE"),
        ("NEW at the version", &[("NEW", 2)], "PENDING"),
        ("CLAIMED at the version", &[("CLAIMED", 2)], "PENDING"),
        ("NEW above the version", &[("NEW", 3)], "PENDING"),
        ("DONE and DEAD only", &[("DONE", 2), ("DEAD", 2)], "DONE"),
        ("NEW below the version", &[("NEW", 1)], "DONE"),
        (
            "DONE beside CLAIMED",
            &[("DONE", 2), ("CLAIMED", 2)],
            "PENDING",
        ),
    ];
    for (label, rows, want) in cases {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, \
             qty, qty_packages, premium_paise, tax_profile, price_state, serial, ref, source, \
             trade_day, version) \
             VALUES ('buy', 'NORMAL', 'UNFIXED_MCX_LATER', 1, 1, 600000, 2, 1500, \
             '{\"tds_rate_bp\": 25}', 'OPEN_UNPRICED', \
             (SELECT coalesce(max(serial), 0) + 1 FROM trade WHERE commodity_id = 1 AND side = 'buy'), \
             'S-' || (SELECT count(*) + 1 FROM trade), 'ui', DATE '2027-01-14', 2) \
             RETURNING id",
        )
        .fetch_one(&mut c)
        .await
        .unwrap();
        for (state, version) in rows {
            sqlx::query(
                "INSERT INTO outbox (kind, payload, due_at, state, claim_until) \
                 VALUES ('reallot', jsonb_build_object('trade_id', $1::bigint, 'version', $2::int), \
                 TIMESTAMPTZ '2999-01-01 00:00:00+00', $3, \
                 CASE WHEN $3 = 'CLAIMED' THEN TIMESTAMPTZ '2999-01-01 00:00:00+00' END)",
            )
            .bind(id)
            .bind(*version)
            .bind(*state)
            .execute(&mut c)
            .await
            .unwrap();
        }

        let (status, body) = get(app.addr, &format!("/v1/trades/{id}")).await;
        assert_eq!(status, 200, "{label}: {body}");
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            json["reallot_state"], want,
            "{label}: GET /v1/trades/{{id}}"
        );
        assert_eq!(json["version"], 2, "{label}: the read bumps no version");

        let want = if want == "PENDING" {
            ReallotState::Pending
        } else {
            ReallotState::Done
        };
        let read = store.read(TradeId::new(id)).await.unwrap().unwrap();
        assert_eq!(read.trade.reallot_state, want, "{label}: Writer::read");
        let rule = toolaah_alloc::pg::reallot_state(&pool, TradeId::new(id), Version::new(2))
            .await
            .unwrap();
        assert_eq!(rule, want, "{label}: the M12 rule");
    }

    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
    db.drop_schema().await;
}

// ----------------------------------------------------------------- sse_hub

#[tokio::test]
async fn sse_hub_cap_and_drop() {
    let hub = sse_hub::Hub::new();
    let mut subs = Vec::new();
    for _ in 0..sse_hub::MAX_CLIENTS {
        subs.push(hub.subscribe("t7").unwrap());
    }
    assert_eq!(sse_hub::MAX_CLIENTS, 32);
    let refused = hub.subscribe("t7").err().expect("client 33 refused");
    assert_eq!(refused.code, ErrorCode::Busy);
    // Dropping a client frees its slot.
    subs.truncate(2);
    assert_eq!(hub.clients(), 2);
    let (mut slow, mut fast) = (subs.remove(0), subs.remove(0));

    for i in 1..=9 {
        hub.publish("t7", "reallot", &format!("{{\"n\":{i}}}"));
        let got = fast.try_recv().expect("fast client gets every event");
        assert_eq!(got.data, format!("{{\"n\":{i}}}"));
    }
    let mut queued = 0;
    while let Some(e) = slow.try_recv() {
        queued += 1;
        assert_ne!(
            e.data, "{\"n\":9}",
            "the 9th is dropped for the full client"
        );
    }
    assert_eq!(queued, sse_hub::CLIENT_QUEUE);
    assert_eq!(sse_hub::CLIENT_QUEUE, 8);
    // Another topic is not delivered.
    hub.publish("t8", "reallot", "{}");
    assert!(fast.try_recv().is_none());
    assert_eq!(sse_hub::HEARTBEAT, Duration::from_secs(15));
    assert_eq!(sse_hub::RETRY_MS, 2000);
}

// --------------------------------------------------------------- scheduler

struct CountGc(AtomicU32);

impl scheduler::AssetGc for CountGc {
    fn run(&self) -> BoxFut<'_, u64> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(0) })
    }
}

#[tokio::test]
async fn scheduler_slots_once_no_burst() {
    // START is 2027-01-15 08:00 UTC = 13:30 IST; recon is due 23:30 IST, 10 h later.
    let clock = clock();
    let recon_calls = Arc::new(AtomicU32::new(0));
    let s = {
        let n = recon_calls.clone();
        state_with(clock.clone(), move |b| {
            let mut r = MockRecon::new();
            r.expect_nightly().returning(move || {
                n.fetch_add(1, Ordering::SeqCst);
                Ok(Vec::new())
            });
            b.set_recon(Arc::new(r));
        })
    };
    let gc = Arc::new(CountGc(AtomicU32::new(0)));
    let mut jobs = scheduler::Jobs::from_state(&s);
    jobs.asset_gc = Some(gc.clone());
    let handle = scheduler::spawn_with(&s, s.shutdown(), jobs);
    settle().await;
    clock.advance(Duration::from_secs(10 * 3600 - 1));
    settle().await;
    assert_eq!(recon_calls.load(Ordering::SeqCst), 0);
    clock.advance(Duration::from_secs(1));
    settle().await;
    assert_eq!(
        recon_calls.load(Ordering::SeqCst),
        1,
        "nightly recon at 23:30 IST"
    );
    // Three days in one jump: one run covers the missed window.
    clock.advance(Duration::from_secs(3 * 86_400));
    settle().await;
    assert_eq!(recon_calls.load(Ordering::SeqCst), 2, "no burst");
    assert_eq!(
        gc.0.load(Ordering::SeqCst),
        1,
        "asset gc once for the window"
    );
    s.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .unwrap()
        .unwrap();
}

// ---------------------------------------------------------------- ack_gate

/// Scripted `pg_stat_replication`; counts reads.
#[derive(Default)]
struct FakeRepl {
    rows: Mutex<Vec<Standby>>,
    down: std::sync::atomic::AtomicBool,
    reads: AtomicU32,
}

impl FakeRepl {
    fn set(&self, streaming: bool, flush: u64, lag: u64) {
        *self.rows.lock().unwrap() = vec![Standby {
            name: "vps".into(),
            streaming,
            flush_lsn: flush,
            flush_lag_ms: Some(lag),
        }];
    }
}

impl Mon for FakeRepl {
    fn fence_probe(&self) -> BoxFut<'_, toolaah_core_bin::state::FenceProbe> {
        Box::pin(async { Err(Error::new(ErrorCode::Internal, "unused")) })
    }

    fn current_wal_lsn(&self) -> BoxFut<'_, u64> {
        Box::pin(async { Ok(0) })
    }

    fn standbys(&self) -> BoxFut<'_, Vec<Standby>> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let rows = self.rows.lock().unwrap().clone();
        let down = self.down.load(Ordering::SeqCst);
        Box::pin(async move {
            if down {
                Err(Error::new(ErrorCode::Internal, "mon connection lost"))
            } else {
                Ok(rows)
            }
        })
    }
}

fn gate(
    s: &AppState,
    clock: &Arc<FakeClock>,
    repl: &Arc<FakeRepl>,
    mode: ack_gate::SyncMode,
) -> Arc<ack_gate::Gate> {
    Arc::new(ack_gate::Gate::new(
        repl.clone(),
        clock.clone(),
        s.ready.clone(),
        mode,
        vec!["vps".into()],
    ))
}

/// AT-NFR-8-a: an UNKNOWN/startup ack waits for the standby flush; stale or missing quorum is
/// 3001 and never falls back to async.
#[tokio::test]
async fn at_nfr_8_a() {
    let clock = clock();
    let s = test_state(clock.clone());
    let repl = Arc::new(FakeRepl::default());
    repl.set(true, 100, 0);
    let g = gate(&s, &clock, &repl, ack_gate::SyncMode::Vps);
    let run = tokio::spawn(g.clone().run(s.shutdown()));
    settle().await;
    assert_eq!(repl.reads.load(Ordering::SeqCst), 1, "first read at start");
    assert!(g.fresh());
    assert_eq!(g.last_read(), Some(clock.monotonic()));

    // Poll interval: 500 ms idle.
    clock.advance(Duration::from_millis(400));
    settle().await;
    assert_eq!(repl.reads.load(Ordering::SeqCst), 1);
    clock.advance(Duration::from_millis(100));
    settle().await;
    assert_eq!(repl.reads.load(Ordering::SeqCst), 2);

    // wait(lsn) stays pending while flush < lsn; polls every 100 ms while it waits.
    let w = {
        let g = g.clone();
        tokio::spawn(async move { g.wait(250).await })
    };
    settle().await;
    assert!(!w.is_finished());
    clock.advance(Duration::from_millis(100));
    settle().await;
    assert_eq!(
        repl.reads.load(Ordering::SeqCst),
        3,
        "100 ms while a row waits"
    );
    assert!(!w.is_finished(), "flush 100 < 250");
    repl.set(true, 250, 0);
    clock.advance(Duration::from_millis(100));
    settle().await;
    tokio::time::timeout(Duration::from_secs(2), w)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    // Back to 500 ms once nothing waits.
    let before = repl.reads.load(Ordering::SeqCst);
    clock.advance(Duration::from_millis(400));
    settle().await;
    assert_eq!(repl.reads.load(Ordering::SeqCst), before);

    // Lag > 50 ms is stale: 3001.
    repl.set(true, 1000, 51);
    clock.advance(Duration::from_millis(100));
    settle().await;
    assert!(!g.fresh());
    assert_eq!(g.wait(10).await.unwrap_err().code, ErrorCode::QuorumLost);

    // No fresh read for more than 1 s: 3001, and a waiter is released with 3001.
    repl.set(true, 1000, 0);
    clock.advance(Duration::from_millis(500));
    settle().await;
    assert!(g.fresh());
    repl.down.store(true, Ordering::SeqCst);
    let w = {
        let g = g.clone();
        tokio::spawn(async move { g.wait(5000).await })
    };
    advance(
        &clock,
        Duration::from_millis(1100),
        Duration::from_millis(100),
    )
    .await;
    assert!(!g.fresh());
    let e = tokio::time::timeout(Duration::from_secs(2), w)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::QuorumLost);
    s.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), run)
        .await
        .unwrap()
        .unwrap();

    // vps with no standby never succeeds: no async fallback.
    let clock = common::clock();
    let s = test_state(clock.clone());
    let none = Arc::new(FakeRepl::default());
    let g = gate(&s, &clock, &none, ack_gate::SyncMode::Vps);
    let run = tokio::spawn(g.clone().run(s.shutdown()));
    for _ in 0..5 {
        advance(
            &clock,
            Duration::from_millis(500),
            Duration::from_millis(100),
        )
        .await;
        assert_eq!(g.wait(0).await.unwrap_err().code, ErrorCode::QuorumLost);
    }
    assert!(!g.fresh());
    s.trigger_shutdown();
    run.await.unwrap();

    // Needed standbys by mode: async 0, vps 1, any1/any2 refused.
    assert_eq!(ack_gate::SyncMode::Async.needed(), Some(0));
    assert_eq!(ack_gate::SyncMode::Vps.needed(), Some(1));
    assert_eq!(ack_gate::SyncMode::Any1.needed(), None);
    assert_eq!(ack_gate::SyncMode::Any2.needed(), None);
    let clock = common::clock();
    let s = test_state(clock.clone());
    let any = gate(&s, &clock, &repl, ack_gate::SyncMode::Any1);
    repl.down.store(false, Ordering::SeqCst);
    any.poll_once().await;
    assert_eq!(any.wait(0).await.unwrap_err().code, ErrorCode::QuorumLost);
}

/// CR-205: `single_node` needs 0 standbys, so a gate with no rows is fresh and `wait` resolves;
/// `vps` with no rows stays stale and `wait` is 3001.
#[tokio::test]
async fn cr_205_single_node_gate() {
    assert_eq!(ack_gate::SyncMode::SingleNode.needed(), Some(0));
    let clock = clock();
    let s = test_state(clock.clone());
    let none = Arc::new(FakeRepl::default());
    let g = gate(&s, &clock, &none, ack_gate::SyncMode::SingleNode);
    g.poll_once().await;
    assert!(g.fresh(), "single_node with no standby rows");
    g.wait(0x9000).await.unwrap();

    let g = gate(&s, &clock, &none, ack_gate::SyncMode::Vps);
    g.poll_once().await;
    assert!(!g.fresh(), "vps with no standby rows");
    let e = g.wait(0).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::QuorumLost);
    assert_eq!(e.code.num(), 3001);
}

#[tokio::test]
async fn ack_gate_fills_slot_and_readiness() {
    let clock = clock();
    let repl = Arc::new(FakeRepl::default());
    repl.set(true, 0x5000, 3);
    let mut b = StateBuilder::new(clock.clone(), Arc::new(MockDb::new()), repl.clone());
    b.set_read(Arc::new(MockRead::new()));
    let s = b.build(Mode::Test).unwrap();
    s.ready.set_db_ok(true);
    s.ready.set_standbys_needed(1);
    let handle = ack_gate::spawn(&s, s.shutdown());
    settle().await;
    assert!(s.is_ready(), "fresh read fills the ack slot and readiness");
    s.ack_wait(0x4000).await.unwrap();
    s.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .unwrap()
        .unwrap();
}

// ------------------------------------------------------------------ ingest

/// Test-only framing: one request line of hex bytes; the child answers `DOC <line>`; any other
/// line (the test harness banner) is skipped.
struct LineCodec;

impl ingest::ChildCodec for LineCodec {
    fn encode(&self, file: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = file
            .iter()
            .flat_map(|b| format!("{b:02x}").into_bytes())
            .collect();
        out.push(b'\n');
        out
    }

    fn decode(&self, buf: &mut Vec<u8>) -> Option<Result<DocExtract, Error>> {
        while let Some(end) = buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buf.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            if let Some(rest) = line.trim_end().strip_prefix("DOC ") {
                let mut d = DocExtract::default();
                d.invoice_no = Some(rest.to_string());
                return Some(Ok(d));
            }
        }
        None
    }
}

/// The stub child: this test binary re-run with `ingest_stub_child stubmode_<mode>`. Outside a
/// stub run it does nothing.
#[test]
fn ingest_stub_child() {
    let Some(mode) = std::env::args().find_map(|a| a.strip_prefix("stubmode_").map(String::from))
    else {
        return;
    };
    if mode == "exit" {
        std::process::exit(3);
    }
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        match mode.as_str() {
            "echo" => println!("DOC {line}"),
            "once" => {
                println!("DOC {line}");
                std::process::exit(0);
            }
            _ => {} // "hang": never answers
        }
    }
}

fn stub(mode: &str) -> ingest::ChildCommand {
    ingest::ChildCommand::new(
        std::env::current_exe().unwrap(),
        [
            "ingest_stub_child",
            &format!("stubmode_{mode}"),
            "--exact",
            "--nocapture",
            "--test-threads=1",
            "-q",
        ]
        .map(String::from),
    )
}

fn ai(times: usize) -> Arc<MockAiAdapter> {
    let mut m = MockAiAdapter::new();
    m.expect_extract()
        .times(times)
        .returning(|_| Ok(ExtractResponse::new(ExtractStatus::Ok, 5, 0)));
    Arc::new(m)
}

fn supervisor(
    mode: &str,
    clock: &Arc<FakeClock>,
    ai: Arc<MockAiAdapter>,
) -> Arc<ingest::Supervisor> {
    Arc::new(ingest::Supervisor::new(
        stub(mode),
        Arc::new(LineCodec),
        clock.clone(),
        ai,
    ))
}

/// AT-FR-63-a: the warm ingest child answers; a hung child is killed at 3 s and the request falls
/// back to AI; an exited child is respawned before the next request.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_fr_63_a() {
    // Warm child answers with the parsed DocExtract.
    let clock = clock();
    let s = test_state(clock.clone());
    let sup = supervisor("echo", &clock, ai(0));
    let run = sup.clone().run(s.shutdown());
    let got = sup
        .doc_extract(b"\x01\xab", ExtractRequest::default())
        .await
        .unwrap();
    match got {
        ingest::Extracted::Child(d) => assert_eq!(d.invoice_no.as_deref(), Some("01ab")),
        other => panic!("expected the child's answer, got {other:?}"),
    }
    assert_eq!((sup.spawns(), sup.kills()), (1, 0));
    s.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), run)
        .await
        .unwrap()
        .unwrap();

    // A child that never answers: killed after 3 s, respawned, served by the AI adapter.
    let wall = tokio::time::Instant::now();
    let clock = common::clock();
    let s = test_state(clock.clone());
    let sup = supervisor("hang", &clock, ai(1));
    let run = sup.clone().run(s.shutdown());
    let req = {
        let sup = sup.clone();
        tokio::spawn(async move { sup.doc_extract(b"x", ExtractRequest::default()).await })
    };
    eventually(|| sup.in_flight()).await;
    clock.advance(ingest::KILL_AFTER - Duration::from_millis(1));
    tokio::task::yield_now().await;
    assert!(!req.is_finished(), "not killed before 3 s");
    clock.advance(Duration::from_millis(1));
    let got = tokio::time::timeout(Duration::from_secs(2), req)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(matches!(got, ingest::Extracted::Ai(_)), "{got:?}");
    assert_eq!(sup.kills(), 1, "one kill");
    assert_eq!(sup.spawns(), 2, "one respawn");
    assert_eq!(sup.fallbacks(), 1, "exactly one AI call");
    assert!(
        wall.elapsed() < Duration::from_secs(1),
        "{:?}",
        wall.elapsed()
    );
    s.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), run)
        .await
        .unwrap()
        .unwrap();

    // A child that exits is respawned before the next request.
    let clock = common::clock();
    let s = test_state(clock.clone());
    let sup = supervisor("once", &clock, ai(0));
    let run = sup.clone().run(s.shutdown());
    for n in 1..=2u32 {
        let got = sup
            .doc_extract(b"\x02", ExtractRequest::default())
            .await
            .unwrap();
        assert!(
            matches!(got, ingest::Extracted::Child(_)),
            "request {n}: {got:?}"
        );
        eventually(|| sup.spawns() == n + 1).await;
    }
    assert_eq!(sup.kills(), 0);
    s.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), run)
        .await
        .unwrap()
        .unwrap();
}

// ------------------------------------------------------------------- smoke

#[tokio::test]
async fn core_bin_workers_incl_ingest_child_super_smoke() {
    assert_eq!(
        workers::MODULES,
        [
            "outbox",
            "sweeper",
            "reallot",
            "sse_hub",
            "scheduler",
            "ack_gate",
            "holding",
            "ingest"
        ]
    );
    let clock = clock();
    let mut b = StateBuilder::new(
        clock.clone(),
        Arc::new(MockDb::new()),
        Arc::new(FakeMon::healthy()),
    );
    fill_except(&mut b, "");
    let s = b.build(Mode::Test).unwrap();
    let handles = app::spawn_all(&s);
    assert_eq!(handles.len(), workers::MODULES.len());
    settle().await;
    advance(&clock, Duration::from_secs(1), Duration::from_millis(100)).await;
    assert!(
        handles.iter().all(|h| !h.is_finished()),
        "workers run until shutdown"
    );
    s.trigger_shutdown();
    let wall = tokio::time::Instant::now();
    tokio::time::timeout(Duration::from_secs(2), async {
        for h in handles {
            h.await.unwrap();
        }
    })
    .await
    .expect("every worker stops within 2 s of shutdown");
    assert!(wall.elapsed() < Duration::from_secs(2));
}
