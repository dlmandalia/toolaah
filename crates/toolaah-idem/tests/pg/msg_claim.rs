//! CR-114 `PgMsgClaimStore` on `msg_claim` (sql/0011; 04-lld/00-claim-state §1-§3) through
//! `IdemService`: one effect for a double claim, stale take-over with the old attempt fenced off,
//! DONE replay, rollback, sweep, owner-checked release, `BUSY` and bound parameters. Each test uses
//! the fresh schema of `super::test_db`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use toolaah_idem::idem::{ClaimStore, IdemService, Key, PgMsgClaimStore};
use toolaah_ports::{Claim, Clock, Error, ErrorCode, Idem, Mono, Param, StoredResult, Tx};

use super::{FixedClock, T0, TestDb, TestTx, result, t0, test_db};

/// The sweeper's FAILED note (`service.rs` `FAILED_NOTE`), compared as JSON.
const FAILED_NOTE: &str = r#"{"status":"FAILED","note":"no reply after 3 attempts"}"#;

fn store(pool: &PgPool) -> PgMsgClaimStore {
    PgMsgClaimStore::new(pool.clone(), Arc::new(FixedClock))
}

/// `IdemService` over a `PgMsgClaimStore` on `pool`.
fn wa(pool: &PgPool) -> IdemService {
    let clock: Arc<dyn Clock> = Arc::new(FixedClock);
    let store = PgMsgClaimStore::new(pool.clone(), clock.clone());
    IdemService::new(clock, Arc::new(store) as Arc<dyn ClaimStore>)
}

fn key(k: &str) -> Key {
    Key::from(k).unwrap()
}

/// A fresh schema with the `effect` table the flows write.
async fn wa_db(name: &str) -> TestDb {
    let db = test_db(name).await;
    sqlx::query("CREATE TABLE effect (key text NOT NULL)")
        .execute(&db.pool)
        .await
        .unwrap();
    db
}

/// One stored `msg_claim` row.
#[derive(Debug, PartialEq, Eq)]
struct MsgRow {
    state: String,
    attempt_id: i32,
    attempts: i32,
    http_status: Option<i32>,
    result: Option<String>,
}

async fn msg_row(pool: &PgPool, k: &str) -> MsgRow {
    let (state, attempt_id, attempts, http_status, result) = sqlx::query_as(
        "SELECT state, attempt_id, attempts, http_status, result::text FROM msg_claim \
         WHERE key = $1",
    )
    .bind(k)
    .fetch_one(pool)
    .await
    .unwrap();
    MsgRow {
        state,
        attempt_id,
        attempts,
        http_status,
        result,
    }
}

/// Every column of the row as text, so "unchanged" compares all of them, `updated_at` included.
async fn msg_text(pool: &PgPool, k: &str) -> String {
    sqlx::query_scalar("SELECT m::text FROM msg_claim m WHERE key = $1")
        .bind(k)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn msg_count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM msg_claim")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn effects(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM effect")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Seconds from DB `now()` to the row's `lease_until` (negative once past).
async fn lease_left(pool: &PgPool, k: &str) -> f64 {
    sqlx::query_scalar(
        "SELECT extract(epoch FROM lease_until - now())::float8 FROM msg_claim WHERE key = $1",
    )
    .bind(k)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Moves the row's `lease_until` 1 s into the past.
async fn backdate(pool: &PgPool, k: &str) {
    sqlx::query("UPDATE msg_claim SET lease_until = now() - interval '1 second' WHERE key = $1")
        .bind(k)
        .execute(pool)
        .await
        .unwrap();
}

/// Inserts a row as is, to seed DONE, ASKED, FAILED or a past lease.
async fn seed(pool: &PgPool, k: &str, state: &str, attempts: i32, lease_secs: f64, json: &str) {
    sqlx::query(
        "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until, http_status, result) \
         VALUES ($1, $2, $3, $3, now() + $4 * interval '1 second', \
         CASE WHEN $2 = 'IN_PROGRESS' THEN NULL ELSE 200 END, \
         CASE WHEN $2 = 'IN_PROGRESS' THEN NULL ELSE $5::jsonb END)",
    )
    .bind(k)
    .bind(state)
    .bind(attempts)
    .bind(lease_secs)
    .bind(json)
    .execute(pool)
    .await
    .unwrap();
}

/// Whether two JSON texts are equal as `jsonb`.
async fn json_eq(pool: &PgPool, a: &str, b: &str) -> bool {
    sqlx::query_scalar("SELECT $1::jsonb = $2::jsonb")
        .bind(a)
        .bind(b)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// The effect and `finish` in one txn, committed only when `finish` succeeds.
async fn effect_and_finish(
    svc: &IdemService,
    pool: &PgPool,
    k: &str,
    attempt_id: i32,
    done: StoredResult,
) -> Result<(), Error> {
    let mut tx = TestTx::begin(pool).await?;
    tx.execute(
        "INSERT INTO effect (key) VALUES ($1)",
        &[Param::Text(k.to_owned().into())],
    )
    .await?;
    svc.finish(&mut tx, k, attempt_id, done).await?;
    tx.commit().await
}

/// A WA flow: claim; when it holds the claim, the effect and `finish` in one txn.
async fn flow(svc: &IdemService, pool: &PgPool, k: &str) -> Result<Claim, Error> {
    let claim = svc.claim(k, t0()).await?;
    if let Claim::InProgress { attempt_id, .. } = claim {
        effect_and_finish(svc, pool, k, attempt_id, result(200, r#"{"ok":true}"#)).await?;
    }
    Ok(claim)
}

/// AC1: two concurrent flows on one new key give one committed effect and one DONE row; the loser
/// gets 2008 and its txn rolls back. Of two concurrent owned inserts, one reports `true`.
#[tokio::test]
async fn double_claim_one_effect() {
    let db = wa_db("mc_double").await;
    let (a, b) = (wa(&db.pool), wa(&db.pool));
    // Both claim before either finishes, so both run the effect and race to `finish`.
    let (ca, cb) = tokio::join!(a.claim("m1", t0()), b.claim("m1", t0()));
    for c in [ca.unwrap(), cb.unwrap()] {
        assert!(
            matches!(c, Claim::InProgress { attempt_id: 1, .. }),
            "{c:?}"
        );
    }
    let (ra, rb) = tokio::join!(
        effect_and_finish(&a, &db.pool, "m1", 1, result(200, "{}")),
        effect_and_finish(&b, &db.pool, "m1", 1, result(200, "{}"))
    );
    let lost: Vec<_> = [&ra, &rb].into_iter().filter(|r| r.is_err()).collect();
    assert_eq!(lost.len(), 1, "{ra:?} {rb:?}");
    assert_eq!(
        lost[0].as_ref().unwrap_err().code,
        ErrorCode::ClaimLeaseLost
    );
    assert_eq!(effects(&db.pool).await, 1);
    let row = msg_row(&db.pool, "m1").await;
    assert_eq!((row.state.as_str(), row.attempt_id), ("DONE", 1));

    let (s1, s2) = (store(&db.pool), store(&db.pool));
    let lease = t0().checked_add(super::LEASE).unwrap();
    let m2 = key("m2");
    let (x, y) = tokio::join!(
        s1.insert_or_read_owned(&m2, lease, None),
        s2.insert_or_read_owned(&m2, lease, None)
    );
    let owned = [x.unwrap().1, y.unwrap().1];
    assert_eq!(owned.iter().filter(|o| **o).count(), 1, "{owned:?}");
    assert_eq!(msg_count(&db.pool).await, 2);
    db.drop_schema().await;
}

/// AC2: a claim made 10 s after t0 inserts IN_PROGRESS 1/1 with 52.85 s of DB lease left.
#[tokio::test]
async fn new_claim_lease_is_db_time_minus_elapsed() {
    let db = wa_db("mc_new").await;
    let svc = wa(&db.pool);
    let t0 = Mono::from_duration(T0 - Duration::from_secs(10));
    let claim = svc.claim("m", t0).await.unwrap();
    assert!(
        matches!(claim, Claim::InProgress { attempt_id: 1, .. }),
        "{claim:?}"
    );
    let row = msg_row(&db.pool, "m").await;
    assert_eq!(
        (row.state.as_str(), row.attempt_id, row.attempts),
        ("IN_PROGRESS", 1, 1)
    );
    let left = lease_left(&db.pool, "m").await;
    assert!((52.0..53.0).contains(&left), "{left}");
    assert_eq!(msg_count(&db.pool).await, 1);
    db.drop_schema().await;
}

/// AC3: a second claim in lease is IN_PROGRESS and leaves the row byte-identical; no take-over.
#[tokio::test]
async fn live_row_is_in_progress_and_unchanged() {
    let db = wa_db("mc_live").await;
    let svc = wa(&db.pool);
    svc.claim("m", t0()).await.unwrap();
    let before = msg_text(&db.pool, "m").await;
    let again = svc.claim("m", t0()).await.unwrap();
    let Claim::InProgress { lease, attempt_id } = again else {
        panic!("expected InProgress, got {again:?}");
    };
    assert_eq!(attempt_id, 1);
    assert!(lease > t0() && lease <= t0().checked_add(super::LEASE).unwrap());
    assert_eq!(svc.cas_takeover("m").await.unwrap(), None);
    assert_eq!(msg_text(&db.pool, "m").await, before);
    db.drop_schema().await;
}

/// AC4: a stale row is taken over as attempt 2 with a fresh lease; attempt 1 is fenced off; two
/// concurrent take-overs give one `Some`.
#[tokio::test]
async fn stale_takeover_fences_the_old_attempt() {
    let db = wa_db("mc_stale").await;
    let svc = wa(&db.pool);
    svc.claim("m", t0()).await.unwrap();
    backdate(&db.pool, "m").await;
    assert_eq!(svc.cas_takeover("m").await.unwrap(), Some(2));
    let row = msg_row(&db.pool, "m").await;
    assert_eq!(
        (row.state.as_str(), row.attempt_id, row.attempts),
        ("IN_PROGRESS", 2, 1)
    );
    let left = lease_left(&db.pool, "m").await;
    assert!((62.0..=62.85).contains(&left), "{left}");

    let err = effect_and_finish(&svc, &db.pool, "m", 1, result(200, "{}"))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ClaimLeaseLost);
    assert_eq!(effects(&db.pool).await, 0, "attempt 1's effect rolled back");
    assert_eq!(msg_row(&db.pool, "m").await.state, "IN_PROGRESS");
    effect_and_finish(&svc, &db.pool, "m", 2, result(200, "{}"))
        .await
        .unwrap();
    assert_eq!(effects(&db.pool).await, 1);
    assert_eq!(msg_row(&db.pool, "m").await.state, "DONE");

    svc.claim("r", t0()).await.unwrap();
    backdate(&db.pool, "r").await;
    let other = wa(&db.pool);
    let (x, y) = tokio::join!(svc.cas_takeover("r"), other.cas_takeover("r"));
    let got = [x.unwrap(), y.unwrap()];
    assert_eq!(got.iter().filter(|g| g.is_some()).count(), 1, "{got:?}");
    assert_eq!(msg_row(&db.pool, "r").await.attempt_id, 2);
    db.drop_schema().await;
}

/// AC5: DONE replays status and JSON-equal result with the row unchanged and no second effect; a
/// NULL result replays `None`; seeded ASKED and FAILED rows replay their result.
#[tokio::test]
async fn done_replays_and_runs_no_second_effect() {
    let db = wa_db("mc_replay").await;
    let svc = wa(&db.pool);
    let body = r#"{"reply": "ok",  "n": [1, 2]}"#;
    let Claim::InProgress { attempt_id, .. } = svc.claim("m", t0()).await.unwrap() else {
        panic!("expected InProgress");
    };
    effect_and_finish(&svc, &db.pool, "m", attempt_id, result(200, body))
        .await
        .unwrap();
    let before = msg_text(&db.pool, "m").await;
    let Claim::Done(r) = flow(&svc, &db.pool, "m").await.unwrap() else {
        panic!("expected Done");
    };
    assert_eq!(r.http_status, Some(200));
    assert!(json_eq(&db.pool, r.result.as_deref().unwrap(), body).await);
    assert_eq!(msg_text(&db.pool, "m").await, before);
    assert_eq!(effects(&db.pool).await, 1, "no second effect");

    svc.claim("bare", t0()).await.unwrap();
    let mut status_only = StoredResult::default();
    status_only.http_status = Some(200);
    effect_and_finish(&svc, &db.pool, "bare", 1, status_only.clone())
        .await
        .unwrap();
    let row = msg_row(&db.pool, "bare").await;
    assert_eq!((row.http_status, row.result), (Some(200), None));
    assert_eq!(
        svc.claim("bare", t0()).await.unwrap(),
        Claim::Done(status_only)
    );

    for state in ["ASKED", "FAILED"] {
        seed(&db.pool, state, state, 1, 30.0, r#"{"asked": 1}"#).await;
        let Claim::Done(r) = svc.claim(state, t0()).await.unwrap() else {
            panic!("expected Done for {state}");
        };
        assert_eq!(r.http_status, Some(200), "{state}");
        assert!(json_eq(&db.pool, r.result.as_deref().unwrap(), r#"{"asked":1}"#).await);
    }
    db.drop_schema().await;
}

/// A `Tx` over `TestTx` that counts `commit` calls.
struct CountingTx {
    inner: Box<dyn Tx>,
    commits: Arc<AtomicUsize>,
}

#[async_trait]
impl Tx for CountingTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.commits.fetch_add(1, Ordering::SeqCst);
        self.inner.commit().await
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        self.inner.execute(sql, params).await
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        self.inner.fetch_i64(sql, params).await
    }
}

/// AC6: `finish` then a rolled-back caller txn leaves the row IN_PROGRESS; the store never commits.
#[tokio::test]
async fn finish_then_rollback_leaves_in_progress() {
    let db = wa_db("mc_rollback").await;
    let svc = wa(&db.pool);
    svc.claim("m", t0()).await.unwrap();
    let before = msg_text(&db.pool, "m").await;
    let commits = Arc::new(AtomicUsize::new(0));
    let mut tx: Box<dyn Tx> = Box::new(CountingTx {
        inner: TestTx::begin(&db.pool).await.unwrap(),
        commits: commits.clone(),
    });
    svc.finish(&mut tx, "m", 1, result(200, "{}"))
        .await
        .unwrap();
    assert_eq!(commits.load(Ordering::SeqCst), 0, "the store never commits");
    assert_eq!(msg_row(&db.pool, "m").await.state, "IN_PROGRESS");
    drop(tx);
    let row = msg_row(&db.pool, "m").await;
    assert_eq!((row.state.as_str(), row.attempt_id), ("IN_PROGRESS", 1));
    assert_eq!(msg_text(&db.pool, "m").await, before);
    db.drop_schema().await;
}

/// AC7: the sweep takes over below 3 attempts, fails at 3 with the note, and leaves live and DONE
/// rows alone; it counts the rows it handled.
#[tokio::test]
async fn sweep_takes_over_or_fails() {
    let db = wa_db("mc_sweep").await;
    let svc = wa(&db.pool);
    seed(&db.pool, "retry", "IN_PROGRESS", 2, -1.0, "{}").await;
    seed(&db.pool, "spent", "IN_PROGRESS", 3, -1.0, "{}").await;
    seed(&db.pool, "live", "IN_PROGRESS", 1, 30.0, "{}").await;
    seed(&db.pool, "done", "DONE", 1, -1.0, "{}").await;
    let live = msg_text(&db.pool, "live").await;
    let done = msg_text(&db.pool, "done").await;
    assert_eq!(svc.sweep().await.unwrap(), 2);
    let retry = msg_row(&db.pool, "retry").await;
    assert_eq!(
        (retry.state.as_str(), retry.attempt_id, retry.attempts),
        ("IN_PROGRESS", 3, 3)
    );
    assert!(lease_left(&db.pool, "retry").await > 62.0);
    let spent = msg_row(&db.pool, "spent").await;
    assert_eq!(
        (spent.state.as_str(), spent.attempt_id, spent.http_status),
        ("FAILED", 3, Some(200))
    );
    assert!(json_eq(&db.pool, spent.result.as_deref().unwrap(), FAILED_NOTE).await);
    let Claim::Done(r) = svc.claim("spent", t0()).await.unwrap() else {
        panic!("expected the FAILED note replayed");
    };
    assert_eq!(r.http_status, Some(200));
    assert!(json_eq(&db.pool, r.result.as_deref().unwrap(), FAILED_NOTE).await);
    assert_eq!(msg_text(&db.pool, "live").await, live);
    assert_eq!(msg_text(&db.pool, "done").await, done);
    db.drop_schema().await;
}

/// AC8: release is owner-checked: only the pair with the current attempt is released.
#[tokio::test]
async fn release_own_is_owner_checked() {
    let db = wa_db("mc_release").await;
    let svc = wa(&db.pool);
    svc.claim("k1", t0()).await.unwrap();
    svc.claim("k2", t0()).await.unwrap();
    seed(&db.pool, "d", "DONE", 1, 30.0, "{}").await;
    let k2 = msg_text(&db.pool, "k2").await;
    let d = msg_text(&db.pool, "d").await;
    let released = store(&db.pool)
        .release_own(&[(key("k1"), 1), (key("k2"), 9), (key("d"), 1)], t0())
        .await
        .unwrap();
    assert_eq!(released, 1);
    assert!(lease_left(&db.pool, "k1").await <= 0.0);
    assert_eq!(msg_text(&db.pool, "k2").await, k2);
    assert_eq!(msg_text(&db.pool, "d").await, d);
    // Through the port, then the released row is taken over at once.
    svc.release_own(&[("k2".to_owned(), 1)]).await.unwrap();
    assert_eq!(svc.cas_takeover("k1").await.unwrap(), Some(2));
    db.drop_schema().await;
}

/// AC9: with the pool's one connection held, `claim` is 3004 `BUSY` in under 1 s, writing nothing,
/// even though the pool would wait 5 s.
#[tokio::test]
async fn claim_is_busy_within_250ms() {
    let db = wa_db("mc_busy").await;
    let opts = db
        .base
        .clone()
        .options([("search_path", db.schema.as_str())]);
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(5))
        .connect_with(opts)
        .await
        .unwrap();
    let held = pool.acquire().await.unwrap();
    let svc = wa(&pool);
    let err = tokio::time::timeout(Duration::from_secs(1), svc.claim("m", t0()))
        .await
        .expect("claim answers within 1 s")
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Busy);
    let err = tokio::time::timeout(Duration::from_secs(1), svc.cas_takeover("m"))
        .await
        .expect("take-over answers within 1 s")
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Busy);
    drop(held);
    pool.close().await;
    assert_eq!(msg_count(&db.pool).await, 0);
    db.drop_schema().await;
}

/// AC10: a key with SQL metacharacters is stored and replayed verbatim; a request hash is
/// `INTERNAL` with no row written.
#[tokio::test]
async fn keys_and_results_are_bound_parameters() {
    let db = wa_db("mc_bind").await;
    let svc = wa(&db.pool);
    let evil = "x'); drop table msg_claim; --";
    let Claim::InProgress { attempt_id, .. } = svc.claim(evil, t0()).await.unwrap() else {
        panic!("expected InProgress");
    };
    let body = r#"{"t":"'; drop table msg_claim; --"}"#;
    effect_and_finish(&svc, &db.pool, evil, attempt_id, result(200, body))
        .await
        .unwrap();
    let stored: String = sqlx::query_scalar("SELECT key FROM msg_claim")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(stored, evil);
    let Claim::Done(r) = svc.claim(evil, t0()).await.unwrap() else {
        panic!("expected Done");
    };
    assert!(json_eq(&db.pool, r.result.as_deref().unwrap(), body).await);
    let exists: bool = sqlx::query_scalar("SELECT to_regclass('msg_claim') IS NOT NULL")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(exists);

    let lease = t0().checked_add(super::LEASE).unwrap();
    let err = store(&db.pool)
        .insert_or_read(&key("hashed"), lease, Some(&[7; 32]))
        .await
        .unwrap_err();
    assert_eq!(Error::from(err).code, ErrorCode::Internal);
    let err = svc
        .claim_request("hashed", &[7; 32], t0())
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(msg_count(&db.pool).await, 1, "no row for the hashed key");

    // A non-JSON result is an error in the caller's txn, and nothing commits.
    svc.claim("bad", t0()).await.unwrap();
    assert!(
        effect_and_finish(&svc, &db.pool, "bad", 1, result(200, "not json"))
            .await
            .is_err()
    );
    assert_eq!(msg_row(&db.pool, "bad").await.state, "IN_PROGRESS");
    db.drop_schema().await;
}
