//! U2.01 shutdown (04-lld/02-w2-core-bin §1, A27): stop accept, cancel AI/parse tasks, drain
//! HTTP <= 10 s, await detached COMMITs <= 20 s, `Idem::release_own(pairs)`, exit 0; and the
//! `release_own` SQL fence on a real database.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); mock closures return it.
#![allow(clippy::result_large_err)]

mod common;

use std::future::pending;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use common::*;
use sqlx::{Connection, Row};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use toolaah_core_bin::app::{self, Http};
use toolaah_core_bin::state::StateBuilder;
use toolaah_idem::idem::{ClaimRow, ClaimStore, IdemService, Key, StoreError};
use toolaah_ports::{Error, ErrorCode, Idem, MockIdem, Mono, StoredResult, Tx};

/// A mock `Idem` whose `release_own` logs "release" and records the pairs.
fn idem(log: &Log, pairs: &Arc<Mutex<Vec<(String, i32)>>>) -> MockIdem {
    let mut m = MockIdem::new();
    let (log, pairs) = (log.clone(), pairs.clone());
    m.expect_release_own().times(1).returning(move |p| {
        log.lock().unwrap().push("release".into());
        pairs.lock().unwrap().extend_from_slice(p);
        Ok(())
    });
    m
}

#[tokio::test]
async fn shutdown_order() {
    let clock = clock();
    let log: Log = Arc::default();
    let pairs = Arc::default();
    let mock = idem(&log, &pairs);
    let app = spawn_app(startup(
        clock.clone(),
        FakeConnector::ok(FakeMon::healthy()),
        move |b: &mut StateBuilder, _| {
            b.set_idem(Arc::new(mock));
            b.mark_mock("Idem");
        },
    ))
    .await;
    let s = &app.state;

    // A cancellable AI/parse task holding claim ("k1", 7), and one that finishes on its own.
    let cancelled: Log = Arc::default();
    {
        let cancelled = cancelled.clone();
        s.spawn_cancellable(Some(("k1".into(), 7)), async move {
            pending::<()>().await;
            cancelled.lock().unwrap().push("ran to the end".into());
        });
    }
    s.spawn_cancellable(Some(("k-done".into(), 1)), async {});
    // A detached COMMIT, released by the test.
    let (commit_tx, commit_rx) = oneshot::channel::<()>();
    {
        let log = log.clone();
        s.spawn_commit(async move {
            let _ = commit_rx.await;
            log.lock().unwrap().push("commit".into());
        });
    }
    settle().await;

    app.stop();
    // New connections are refused once shutdown starts.
    let addr = app.addr;
    tokio::time::timeout(Duration::from_secs(5), async {
        while TcpStream::connect(addr).await.is_ok() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    settle().await;
    assert!(
        log.lock().unwrap().is_empty(),
        "release_own waits for the COMMIT"
    );
    assert!(!app.done.is_finished());

    commit_tx.send(()).unwrap();
    assert_eq!(app.done.await.unwrap(), 0);
    assert_eq!(*log.lock().unwrap(), ["commit", "release"]);
    assert_eq!(*pairs.lock().unwrap(), [("k1".to_string(), 7)]);
    assert!(
        cancelled.lock().unwrap().is_empty(),
        "the task was cancelled"
    );
}

#[tokio::test]
async fn shutdown_caps() {
    let clock = clock();
    let log: Log = Arc::default();
    let pairs: Arc<Mutex<Vec<(String, i32)>>> = Arc::default();
    let mut b = StateBuilder::new(
        clock.clone(),
        Arc::new(toolaah_ports::MockDb::new()),
        Arc::new(FakeMon::healthy()),
    );
    b.set_idem(Arc::new(idem(&log, &pairs)));
    let state = b.build(toolaah_core_bin::state::Mode::Test).unwrap();

    for i in 0..65 {
        state.spawn_cancellable(Some((format!("k{i}"), i)), pending::<()>());
    }
    state.spawn_commit(pending::<()>());
    // A request that never finishes.
    let http = Http::new(tokio::spawn(pending::<()>()));

    let stop = {
        let state = state.clone();
        tokio::spawn(async move { app::graceful_stop(&state, http).await })
    };
    settle().await;
    advance(
        &clock,
        Duration::from_millis(9_900),
        Duration::from_millis(100),
    )
    .await;
    assert!(!stop.is_finished(), "drain runs until 10 s");
    // 10 s drain cap, then the 20 s COMMIT cap.
    advance(
        &clock,
        Duration::from_millis(100),
        Duration::from_millis(100),
    )
    .await;
    advance(
        &clock,
        Duration::from_millis(19_900),
        Duration::from_millis(100),
    )
    .await;
    assert!(!stop.is_finished(), "COMMIT wait runs until 20 s");
    assert!(log.lock().unwrap().is_empty());
    advance(
        &clock,
        Duration::from_millis(100),
        Duration::from_millis(100),
    )
    .await;
    eventually(|| stop.is_finished()).await;
    assert_eq!(stop.await.unwrap(), 0);
    assert_eq!(*log.lock().unwrap(), ["release"]);
    assert_eq!(pairs.lock().unwrap().len(), 64, "at most 64 pairs");
}

/// `ClaimStore` on Postgres for `release_own` only: the A27 statement of 04-lld/02-w2-core-bin §1
/// in its own txn with `lock_timeout 1 s`. toolaah-idem's Postgres store (CR-108) is on
/// `idempotency_key`, not `msg_claim` (evidence/U2.01/defects.md), so the fence test binds
/// `IdemService` to this one.
struct PgReleaseStore {
    db: TestDb,
}

const RELEASE_SQL: &str = "UPDATE msg_claim m SET lease_until = now() \
     FROM unnest($1::text[], $2::int[]) t(k, a) \
     WHERE m.key = t.k AND m.attempt_id = t.a AND m.state = 'IN_PROGRESS'";

impl PgReleaseStore {
    async fn release(&self, pairs: &[(Key, i32)]) -> Result<u64, sqlx::Error> {
        let keys: Vec<String> = pairs.iter().map(|(k, _)| k.to_string()).collect();
        let ids: Vec<i32> = pairs.iter().map(|(_, a)| *a).collect();
        let mut c = self.db.connect().await;
        let mut tx = c.begin().await?;
        sqlx::query("SET LOCAL lock_timeout = '1s'")
            .execute(&mut *tx)
            .await?;
        let n = sqlx::query(RELEASE_SQL)
            .bind(keys)
            .bind(ids)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        tx.commit().await?;
        Ok(n)
    }
}

fn unused() -> StoreError {
    StoreError::Other(Box::new(Error::new(
        ErrorCode::Internal,
        "only release_own is bound",
    )))
}

#[async_trait]
impl ClaimStore for PgReleaseStore {
    async fn insert_or_read(
        &self,
        _: &Key,
        _: Mono,
        _: Option<&[u8; 32]>,
    ) -> Result<ClaimRow, StoreError> {
        Err(unused())
    }
    async fn take_over(
        &self,
        _: &Key,
        _: Mono,
        _: Mono,
        _: bool,
    ) -> Result<Option<i32>, StoreError> {
        Err(unused())
    }
    async fn finish(
        &self,
        _: &mut Box<dyn Tx>,
        _: &Key,
        _: i32,
        _: StoredResult,
    ) -> Result<bool, StoreError> {
        Err(unused())
    }
    async fn expired(&self, _: Mono) -> Result<Vec<ClaimRow>, StoreError> {
        Err(unused())
    }
    async fn fail(&self, _: &Key, _: Mono, _: StoredResult) -> Result<bool, StoreError> {
        Err(unused())
    }
    async fn release_own(&self, pairs: &[(Key, i32)], _now: Mono) -> Result<u64, StoreError> {
        self.release(pairs).await.map_err(|e| {
            StoreError::Other(Box::new(Error::new(ErrorCode::Internal, e.to_string())))
        })
    }
}

/// Row `key` as text, so "unchanged" compares every column.
async fn row(c: &mut sqlx::PgConnection, key: &str) -> String {
    sqlx::query("SELECT m::text FROM msg_claim m WHERE key = $1")
        .bind(key)
        .fetch_one(c)
        .await
        .unwrap()
        .get(0)
}

async fn released(c: &mut sqlx::PgConnection, key: &str) -> bool {
    sqlx::query(
        "SELECT lease_until <= now() AND state = 'IN_PROGRESS' AND attempt_id = 1 \
         FROM msg_claim WHERE key = $1",
    )
    .bind(key)
    .fetch_one(c)
    .await
    .unwrap()
    .get(0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn release_own_sql_fence() {
    let Some(db) = test_db("fence", &["0011_msg_claim.sql"]).await else {
        require_pg::skip("SKIP db: no test database");
        return;
    };
    let mut c = db.connect().await;
    sqlx::raw_sql(
        "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) VALUES \
         ('a', 'IN_PROGRESS', 1, 1, now() + interval '60 s'), \
         ('b', 'IN_PROGRESS', 2, 2, now() + interval '60 s'), \
         ('c', 'DONE', 1, 1, now() + interval '60 s'), \
         ('d', 'IN_PROGRESS', 1, 1, now() + interval '60 s')",
    )
    .execute(&mut c)
    .await
    .unwrap();
    let (b0, c0, d0) = (
        row(&mut c, "b").await,
        row(&mut c, "c").await,
        row(&mut c, "d").await,
    );

    // (d) is locked by another open transaction, like a detached COMMIT.
    let mut locker = db.connect().await;
    let mut held = locker.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM msg_claim WHERE key = 'd' FOR UPDATE")
        .execute(&mut *held)
        .await
        .unwrap();

    let schema = db.clone();
    let clock = clock();
    let idem = IdemService::new(clock, Arc::new(PgReleaseStore { db }));
    let own = |k: &str, a: i32| (k.to_string(), a);
    let batch = [own("a", 1), own("b", 1), own("c", 1)];

    idem.release_own(&batch).await.unwrap();
    assert!(released(&mut c, "a").await, "(a) released");
    assert_eq!(row(&mut c, "b").await, b0, "(b) taken over: unchanged");
    assert_eq!(row(&mut c, "c").await, c0, "(c) DONE: unchanged");

    // The locked row is not waited on: the call returns within 1.5 s and leaves it unchanged.
    let locked = tokio::time::timeout(
        Duration::from_millis(1500),
        idem.release_own(&[own("d", 1)]),
    )
    .await;
    assert!(locked.is_ok(), "release_own hung on a locked row");
    assert_eq!(row(&mut c, "d").await, d0, "(d) locked: unchanged");
    held.rollback().await.unwrap();

    // Idempotent: a second call leaves (a) released and the others unchanged.
    idem.release_own(&batch).await.unwrap();
    assert!(released(&mut c, "a").await);
    assert_eq!(row(&mut c, "b").await, b0);
    assert_eq!(row(&mut c, "c").await, c0);
    assert_eq!(row(&mut c, "d").await, d0);

    drop(c);
    schema.drop_schema().await;
}
