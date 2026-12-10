#![cfg(feature = "pg-tests")]
//! CR-108 `PgClaimStore` on `idempotency_key` (contracts/sql/0223; ADR-028) and, in `msg_claim.rs`,
//! CR-114 `PgMsgClaimStore` on `msg_claim` (sql/0011) through `IdemService`, against a test
//! database. Each test builds a fresh schema with 0223, 0011 and 0015's `msg_claim_lease_ix` and
//! drops it at the end. The
//! target builds only with `--features pg-tests`; then each test reads `TOOLAAH_TEST_PG_URL` (else
//! `TOOLAAH_TEST_DB_URL`) and fails when both are unset or the server cannot be reached (no skip).
//! The schema is created by the URL's role, so the privilege test needs a role other than
//! `toolaah_app` (an owner holds every privilege). 0014 is not applied: it grants and revokes on
//! tables a fresh schema lacks; the harness only makes sure the `toolaah_app` role exists, as 0014
//! does. `TestTx` is a test-only `Tx` over a sqlx txn with `lock_timeout` 1 s, as in
//! `toolaah-outbox/tests/pg/main.rs`.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on helpers returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod msg_claim;

use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use sqlx::postgres::{PgArguments, PgConnectOptions, PgPoolOptions};
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool, Postgres, Row, Transaction};
use toolaah_idem::idem::{
    ClaimStore, IdemService, LEASE, PgClaimStore, REST_ROUTE, RestClaim, rest_request_hash,
};
use toolaah_ports::{
    Claim, Clock, Error, ErrorCode, Idem, IstDate, Mono, Param, StoredResult, Tx, UtcTime,
};

const HASH_A: [u8; 32] = [0xa1; 32];
const HASH_B: [u8; 32] = [0xb2; 32];

/// The URL variable; `ALIAS_VAR` is read only when it is unset or empty.
const URL_VAR: &str = "TOOLAAH_TEST_PG_URL";
const ALIAS_VAR: &str = "TOOLAAH_TEST_DB_URL";

/// 0014's role step for `toolaah_app` alone: 0223 grants to it.
const APP_ROLE: &str = "do $$ begin \
     if not exists (select from pg_roles where rolname = 'toolaah_app') then \
     create role toolaah_app login; end if; end $$";

/// Serialises `APP_ROLE` across parallel tests: roles are cluster-wide, so two tests on a fresh
/// cluster both pass the existence check and the second `create role` fails (as in
/// `toolaah-do/tests/pg/harness.rs`).
const ROLE_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_cr108_role'))";
const ROLE_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_cr108_role'))";

/// Clock fixed at monotonic 1000 s.
struct FixedClock;

const T0: Duration = Duration::from_secs(1_000);

impl Clock for FixedClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(0)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(T0)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

/// A fresh schema with 0223, a pool on it, and the `/v1` service.
struct TestDb {
    pool: PgPool,
    svc: IdemService,
    base: PgConnectOptions,
    schema: String,
}

impl TestDb {
    /// `IdemService` over a `PgClaimStore` for `route` on this schema.
    fn service(&self, route: &'static str) -> IdemService {
        let clock: Arc<dyn Clock> = Arc::new(FixedClock);
        let store = PgClaimStore::new(self.pool.clone(), clock.clone(), route);
        IdemService::new(clock, Arc::new(store) as Arc<dyn ClaimStore>)
    }

    async fn tx(&self) -> Box<dyn Tx> {
        TestTx::begin(&self.pool).await.unwrap()
    }

    /// Closes the pool and drops the schema.
    async fn drop_schema(self) {
        self.pool.close().await;
        let mut c = PgConnection::connect_with(&self.base).await.unwrap();
        sqlx::raw_sql(AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS {} CASCADE",
            self.schema
        )))
        .execute(&mut c)
        .await
        .unwrap();
    }
}

/// A new schema `cr108_{name}_{pid}` with 0223 applied. Panics, naming `TOOLAAH_TEST_PG_URL`, when
/// both variables are unset, the URL is invalid or the connection fails.
async fn test_db(name: &str) -> TestDb {
    let url = [URL_VAR, ALIAS_VAR]
        .into_iter()
        .map(|v| std::env::var(v).unwrap_or_default())
        .find(|u| !u.is_empty())
        .unwrap_or_else(|| {
            panic!("{URL_VAR} (and {ALIAS_VAR}) is unset or empty: set it to a postgres:// URL")
        });
    let schema = format!("cr108_{name}_{}", std::process::id());
    let base = PgConnectOptions::from_str(&url)
        .unwrap_or_else(|_| panic!("{URL_VAR} is not a valid postgres:// URL"));
    let mut c = PgConnection::connect_with(&base).await.unwrap_or_else(|e| {
        panic!(
            "cannot connect to {}:{} from {URL_VAR}: {e}",
            base.get_host(),
            base.get_port()
        )
    });
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    sqlx::raw_sql(ROLE_LOCK).execute(&mut c).await.unwrap();
    sqlx::raw_sql(APP_ROLE).execute(&mut c).await.unwrap();
    sqlx::raw_sql(ROLE_UNLOCK).execute(&mut c).await.unwrap();
    let opts = base.clone().options([("search_path", schema.as_str())]);
    let mut c = PgConnection::connect_with(&opts).await.unwrap();
    for file in ["0223_idempotency_key.sql", "0011_msg_claim.sql"] {
        sqlx::raw_sql(AssertSqlSafe(sql_file(file)))
            .execute(&mut c)
            .await
            .unwrap();
    }
    // 0015 alone indexes tables a fresh schema lacks; only its `msg_claim_lease_ix` line runs.
    let index = sql_file("0015_ledger_indexes.sql")
        .lines()
        .find(|l| l.contains("msg_claim_lease_ix"))
        .unwrap()
        .to_owned();
    sqlx::raw_sql(AssertSqlSafe(index))
        .execute(&mut c)
        .await
        .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(opts)
        .await
        .unwrap();
    let clock: Arc<dyn Clock> = Arc::new(FixedClock);
    let store = PgClaimStore::new(pool.clone(), clock.clone(), REST_ROUTE);
    let svc = IdemService::new(clock, Arc::new(store) as Arc<dyn ClaimStore>);
    TestDb {
        pool,
        svc,
        base,
        schema,
    }
}

/// The text of `contracts/sql/{file}`.
fn sql_file(file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/sql")
        .join(file);
    std::fs::read_to_string(path).unwrap()
}

fn map(e: sqlx::Error) -> Error {
    Error::new(ErrorCode::Internal, format!("db: {e}"))
}

fn bind<'q>(
    mut q: Query<'q, Postgres, PgArguments>,
    params: &[Param],
) -> Query<'q, Postgres, PgArguments> {
    for p in params {
        q = match *p {
            Param::I64(v) => q.bind(v),
            Param::Text(ref v) => q.bind(v.to_string()),
            Param::Bool(v) => q.bind(v),
        };
    }
    q
}

/// Test-only `Tx`: BEGIN, `lock_timeout` 1 s, `execute` / `fetch_i64` / `commit`; dropping it rolls
/// back.
struct TestTx {
    tx: Transaction<'static, Postgres>,
}

impl TestTx {
    async fn begin(pool: &PgPool) -> Result<Box<dyn Tx>, Error> {
        let mut tx = pool.begin().await.map_err(map)?;
        sqlx::query("SET LOCAL lock_timeout = '1s'")
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        Ok(Box::new(TestTx { tx }))
    }
}

#[async_trait]
impl Tx for TestTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.tx.commit().await.map_err(map)
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        let done = bind(sqlx::query(sql), params)
            .execute(&mut *self.tx)
            .await
            .map_err(map)?;
        Ok(done.rows_affected())
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        let row = bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(map)?;
        row.map(|r| r.try_get::<i64, _>(0)).transpose().map_err(map)
    }
}

/// One stored row; `response` read back as text.
#[derive(Debug, PartialEq, Eq)]
struct Stored {
    route: String,
    request_hash: Option<Vec<u8>>,
    state: String,
    http_status: Option<i16>,
    response: Option<String>,
    done_at_set: bool,
}

async fn stored(pool: &PgPool, key: &str, route: &str) -> Stored {
    let r = sqlx::query(
        "SELECT route, request_hash, state, http_status, convert_from(response, 'UTF8'), \
         done_at IS NOT NULL FROM idempotency_key WHERE key = $1 AND route = $2",
    )
    .bind(key)
    .bind(route)
    .fetch_one(pool)
    .await
    .unwrap();
    Stored {
        route: r.get(0),
        request_hash: r.get(1),
        state: r.get(2),
        http_status: r.get(3),
        response: r.get(4),
        done_at_set: r.get(5),
    }
}

/// Every column of the row as text, so "unchanged" compares all of them.
async fn row_text(pool: &PgPool, key: &str) -> String {
    sqlx::query_scalar("SELECT k::text FROM idempotency_key k WHERE key = $1 AND route = '/v1'")
        .bind(key)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM idempotency_key")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Seconds between `now()` and the row's `created_at`.
async fn age_secs(pool: &PgPool, key: &str) -> f64 {
    sqlx::query_scalar(
        "SELECT extract(epoch FROM now() - created_at)::float8 FROM idempotency_key \
         WHERE key = $1 AND route = '/v1'",
    )
    .bind(key)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Moves the row's lease start 63 s back, past the 62.85 s lease.
async fn backdate(pool: &PgPool, key: &str) {
    sqlx::query(
        "UPDATE idempotency_key SET created_at = now() - interval '63 seconds' \
         WHERE key = $1 AND route = '/v1'",
    )
    .bind(key)
    .execute(pool)
    .await
    .unwrap();
}

fn result(status: u16, body: &str) -> StoredResult {
    let mut r = StoredResult::default();
    r.http_status = Some(status);
    r.result = Some(body.to_owned());
    r
}

fn t0() -> Mono {
    Mono::from_duration(T0)
}

#[tokio::test]
async fn claim_inserts_one_claimed_row() {
    let db = test_db("claim").await;
    let claim = db.svc.claim_request("k", &HASH_A, t0()).await.unwrap();
    assert_eq!(
        claim,
        Claim::InProgress {
            lease: t0().checked_add(LEASE).unwrap(),
            attempt_id: 1
        }
    );
    assert_eq!(count(&db.pool).await, 1);
    let s = stored(&db.pool, "k", "/v1").await;
    assert_eq!(
        s,
        Stored {
            route: REST_ROUTE.to_owned(),
            request_hash: Some(HASH_A.to_vec()),
            state: "CLAIMED".to_owned(),
            http_status: None,
            response: None,
            done_at_set: false,
        }
    );
    // The port's `claim` stores no hash.
    db.svc.claim("bare", t0()).await.unwrap();
    assert_eq!(stored(&db.pool, "bare", "/v1").await.request_hash, None);
    db.drop_schema().await;
}

#[tokio::test]
async fn done_row_replays_status_and_body() {
    let db = test_db("replay").await;
    sqlx::query(
        "INSERT INTO idempotency_key (key, route, request_hash, state, http_status, response, \
         done_at) VALUES ('k', '/v1', NULL, 'DONE', 201, convert_to('{\"id\":7}', 'UTF8'), now())",
    )
    .execute(&db.pool)
    .await
    .unwrap();
    let before = row_text(&db.pool, "k").await;
    assert_eq!(
        db.svc.claim("k", t0()).await.unwrap(),
        Claim::Done(result(201, r#"{"id":7}"#))
    );
    assert_eq!(row_text(&db.pool, "k").await, before);
    assert_eq!(count(&db.pool).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn fresh_claimed_row_is_in_progress_and_unchanged() {
    let db = test_db("inflight").await;
    db.svc.claim_request("k", &HASH_A, t0()).await.unwrap();
    let before = row_text(&db.pool, "k").await;
    for again in [
        db.svc.claim("k", t0()).await.unwrap(),
        db.svc.claim_request("k", &HASH_A, t0()).await.unwrap(),
    ] {
        let Claim::InProgress { lease, attempt_id } = again else {
            panic!("expected InProgress, got {again:?}");
        };
        assert_eq!(attempt_id, 1);
        // The lease left on the row, read from DB time: inside (t0, t0 + LEASE].
        assert!(lease > t0() && lease <= t0().checked_add(LEASE).unwrap());
    }
    assert_eq!(row_text(&db.pool, "k").await, before);
    assert_eq!(count(&db.pool).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn other_request_hash_is_validation_row_unchanged() {
    let db = test_db("hash").await;
    db.svc.claim_request("k", &HASH_A, t0()).await.unwrap();
    let before = row_text(&db.pool, "k").await;
    let err = db.svc.claim_request("k", &HASH_B, t0()).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(row_text(&db.pool, "k").await, before);
    // The same on a DONE row: no replay for another body.
    let mut tx = db.tx().await;
    db.svc
        .finish(&mut tx, "k", 1, result(201, "{}"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let done = row_text(&db.pool, "k").await;
    let err = db.svc.claim_request("k", &HASH_B, t0()).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(row_text(&db.pool, "k").await, done);
    db.drop_schema().await;
}

#[tokio::test]
async fn finish_then_commit_writes_done() {
    let db = test_db("commit").await;
    db.svc.claim_request("k", &HASH_A, t0()).await.unwrap();
    db.svc.claim("empty", t0()).await.unwrap();
    let mut tx = db.tx().await;
    db.svc
        .finish(&mut tx, "k", 1, result(201, r#"{"id":1}"#))
        .await
        .unwrap();
    // A `None` status and body are stored as NULL.
    db.svc
        .finish(&mut tx, "empty", 1, StoredResult::default())
        .await
        .unwrap();
    // Not visible before the caller commits.
    assert_eq!(stored(&db.pool, "k", "/v1").await.state, "CLAIMED");
    tx.commit().await.unwrap();
    let s = stored(&db.pool, "k", "/v1").await;
    assert_eq!(
        (
            s.state.as_str(),
            s.http_status,
            s.response.as_deref(),
            s.done_at_set
        ),
        ("DONE", Some(201), Some(r#"{"id":1}"#), true)
    );
    let e = stored(&db.pool, "empty", "/v1").await;
    assert_eq!(
        (e.state.as_str(), e.http_status, e.response, e.done_at_set),
        ("DONE", None, None, true)
    );
    assert_eq!(
        db.svc.claim("empty", t0()).await.unwrap(),
        Claim::Done(StoredResult::default())
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn finish_then_rollback_leaves_no_done_row() {
    let db = test_db("rollback").await;
    db.svc.claim_request("k", &HASH_A, t0()).await.unwrap();
    db.svc.claim_request("j", &HASH_A, t0()).await.unwrap();
    let before = (row_text(&db.pool, "k").await, row_text(&db.pool, "j").await);
    // Dropped without commit.
    let mut tx = db.tx().await;
    db.svc
        .finish(&mut tx, "k", 1, result(201, "{}"))
        .await
        .unwrap();
    drop(tx);
    // Rolled back by a failing business statement after finish: the txn aborts and never commits.
    let mut tx = db.tx().await;
    db.svc
        .finish(&mut tx, "j", 1, result(201, "{}"))
        .await
        .unwrap();
    assert!(tx.execute("SELECT 1/0", &[]).await.is_err());
    // COMMIT on an aborted txn rolls it back, whatever it returns.
    let _ = tx.commit().await;
    for key in ["k", "j"] {
        let s = stored(&db.pool, key, "/v1").await;
        assert_eq!(
            (s.state.as_str(), s.http_status, s.response, s.done_at_set),
            ("CLAIMED", None, None, false),
            "{key}"
        );
    }
    assert_eq!(
        (row_text(&db.pool, "k").await, row_text(&db.pool, "j").await),
        before
    );
    assert!(matches!(
        db.svc.claim("k", t0()).await.unwrap(),
        Claim::InProgress { .. }
    ));
    db.drop_schema().await;
}

#[tokio::test]
async fn second_finish_after_done_is_lease_lost() {
    let db = test_db("second").await;
    db.svc.claim("k", t0()).await.unwrap();
    let mut tx = db.tx().await;
    db.svc
        .finish(&mut tx, "k", 1, result(201, "{}"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let before = row_text(&db.pool, "k").await;
    let mut tx = db.tx().await;
    let err = db
        .svc
        .finish(&mut tx, "k", 1, result(500, "late"))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ClaimLeaseLost);
    drop(tx);
    // An unknown key is lease-lost too.
    let mut tx = db.tx().await;
    let err = db
        .svc
        .finish(&mut tx, "missing", 1, result(201, "{}"))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ClaimLeaseLost);
    drop(tx);
    assert_eq!(row_text(&db.pool, "k").await, before);
    db.drop_schema().await;
}

#[tokio::test]
async fn take_over_only_on_a_stale_row() {
    let db = test_db("takeover").await;
    db.svc.claim("k", t0()).await.unwrap();
    let before = row_text(&db.pool, "k").await;
    assert_eq!(db.svc.cas_takeover("k").await.unwrap(), None, "fresh");
    assert_eq!(row_text(&db.pool, "k").await, before);
    assert_eq!(db.svc.cas_takeover("missing").await.unwrap(), None);
    backdate(&db.pool, "k").await;
    assert!(age_secs(&db.pool, "k").await > 62.85);
    assert_eq!(db.svc.cas_takeover("k").await.unwrap(), Some(1), "stale");
    // `created_at` is reset to the take-over time, so the row is fresh again.
    assert!(age_secs(&db.pool, "k").await < 5.0);
    assert_eq!(db.svc.cas_takeover("k").await.unwrap(), None);
    // A stale DONE row is never taken over.
    let mut tx = db.tx().await;
    db.svc
        .finish(&mut tx, "k", 1, result(201, "{}"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    backdate(&db.pool, "k").await;
    assert_eq!(db.svc.cas_takeover("k").await.unwrap(), None, "done");
    // The sweep never touches REST claims.
    db.svc.claim("stuck", t0()).await.unwrap();
    backdate(&db.pool, "stuck").await;
    let stuck = row_text(&db.pool, "stuck").await;
    assert_eq!(db.svc.sweep().await.unwrap(), 0);
    assert_eq!(row_text(&db.pool, "stuck").await, stuck);
    db.drop_schema().await;
}

#[tokio::test]
async fn release_own_makes_a_claimed_row_stale() {
    let db = test_db("release").await;
    db.svc.claim("k", t0()).await.unwrap();
    db.svc.claim("other", t0()).await.unwrap();
    let other = row_text(&db.pool, "other").await;
    assert_eq!(db.svc.cas_takeover("k").await.unwrap(), None);
    db.svc
        .release_own(&[("k".to_owned(), 1), ("unknown".to_owned(), 1)])
        .await
        .unwrap();
    assert!(age_secs(&db.pool, "k").await >= 62.85);
    assert_eq!(row_text(&db.pool, "other").await, other);
    assert_eq!(
        count(&db.pool).await,
        2,
        "no row inserted for an unknown key"
    );
    assert_eq!(db.svc.cas_takeover("k").await.unwrap(), Some(1));
    db.drop_schema().await;
}

#[tokio::test]
async fn route_is_an_independent_claim() {
    let db = test_db("route").await;
    let other = db.service("/other");
    db.svc.claim_request("k", &HASH_A, t0()).await.unwrap();
    // Another route: a new claim, even with another hash.
    assert!(matches!(
        other.claim_request("k", &HASH_B, t0()).await.unwrap(),
        Claim::InProgress { .. }
    ));
    assert_eq!(count(&db.pool).await, 2);
    let mut tx = db.tx().await;
    other
        .finish(&mut tx, "k", 1, result(200, "other"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(stored(&db.pool, "k", "/v1").await.state, "CLAIMED");
    assert_eq!(stored(&db.pool, "k", "/other").await.state, "DONE");
    assert!(matches!(
        db.svc.claim("k", t0()).await.unwrap(),
        Claim::InProgress { .. }
    ));
    assert_eq!(
        other.claim("k", t0()).await.unwrap(),
        Claim::Done(result(200, "other"))
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn app_role_has_select_insert_update_only() {
    let db = test_db("grants").await;
    let row = sqlx::query(
        "SELECT has_table_privilege('toolaah_app', 'idempotency_key', 'SELECT'), \
         has_table_privilege('toolaah_app', 'idempotency_key', 'INSERT'), \
         has_table_privilege('toolaah_app', 'idempotency_key', 'UPDATE'), \
         has_table_privilege('toolaah_app', 'idempotency_key', 'DELETE'), \
         has_table_privilege('toolaah_app', 'idempotency_key', 'TRUNCATE')",
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    let got: [bool; 5] = [row.get(0), row.get(1), row.get(2), row.get(3), row.get(4)];
    assert_eq!(got, [true, true, true, false, false]);
    db.drop_schema().await;
}

// ---- CR-100: `claim_rest` on `idempotency_key` ----------------------------------------------

#[tokio::test]
async fn claim_rest_first_call_runs_one_claimed_row() {
    let db = test_db("rest_run").await;
    assert_eq!(
        db.svc.claim_rest("k", &HASH_A, t0()).await.unwrap(),
        RestClaim::Run { attempt_id: 1 }
    );
    assert_eq!(count(&db.pool).await, 1);
    let s = stored(&db.pool, "k", "/v1").await;
    assert_eq!(
        (s.state.as_str(), s.request_hash, s.done_at_set),
        ("CLAIMED", Some(HASH_A.to_vec()), false)
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn claim_rest_in_lease_is_in_progress_row_unchanged() {
    let db = test_db("rest_inflight").await;
    db.svc.claim_rest("k", &HASH_A, t0()).await.unwrap();
    let before = row_text(&db.pool, "k").await;
    assert_eq!(
        db.svc.claim_rest("k", &HASH_A, t0()).await.unwrap(),
        RestClaim::InProgress
    );
    assert_eq!(row_text(&db.pool, "k").await, before);
    assert_eq!(count(&db.pool).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn claim_rest_after_finish_and_commit_replays() {
    let db = test_db("rest_replay").await;
    let RestClaim::Run { attempt_id } = db.svc.claim_rest("k", &HASH_A, t0()).await.unwrap() else {
        panic!("expected Run");
    };
    let mut tx = db.tx().await;
    db.svc
        .finish(&mut tx, "k", attempt_id, result(201, r#"{"id":7}"#))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let before = row_text(&db.pool, "k").await;
    assert_eq!(
        db.svc.claim_rest("k", &HASH_A, t0()).await.unwrap(),
        RestClaim::Replay(result(201, r#"{"id":7}"#))
    );
    assert_eq!(row_text(&db.pool, "k").await, before);
    assert_eq!(count(&db.pool).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn claim_rest_other_hash_is_validation_row_unchanged() {
    let db = test_db("rest_hash").await;
    db.svc.claim_rest("k", &HASH_A, t0()).await.unwrap();
    let before = row_text(&db.pool, "k").await;
    let err = db.svc.claim_rest("k", &HASH_B, t0()).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(row_text(&db.pool, "k").await, before);
    // Stale: another hash still takes nothing over.
    backdate(&db.pool, "k").await;
    let stale = row_text(&db.pool, "k").await;
    let err = db.svc.claim_rest("k", &HASH_B, t0()).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(row_text(&db.pool, "k").await, stale);
    db.drop_schema().await;
}

#[tokio::test]
async fn claim_rest_after_rollback_and_backdate_runs_on_the_same_row() {
    let db = test_db("rest_rollback").await;
    db.svc.claim_rest("k", &HASH_A, t0()).await.unwrap();
    let mut tx = db.tx().await;
    db.svc
        .finish(&mut tx, "k", 1, result(201, "{}"))
        .await
        .unwrap();
    // Dropped without commit: the business txn and DONE roll back together.
    drop(tx);
    assert_eq!(stored(&db.pool, "k", "/v1").await.state, "CLAIMED");
    backdate(&db.pool, "k").await;
    assert_eq!(
        db.svc.claim_rest("k", &HASH_A, t0()).await.unwrap(),
        RestClaim::Run { attempt_id: 1 }
    );
    assert!(age_secs(&db.pool, "k").await < 5.0, "lease restarted");
    assert_eq!(count(&db.pool).await, 1);
    let mut tx = db.tx().await;
    db.svc
        .finish(&mut tx, "k", 1, result(201, "{}"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(stored(&db.pool, "k", "/v1").await.state, "DONE");
    db.drop_schema().await;
}

#[tokio::test]
async fn claim_rest_concurrent_new_key_runs_once() {
    let db = test_db("rest_race").await;
    let other = db.service(REST_ROUTE);
    let (a, b) = tokio::join!(
        db.svc.claim_rest("k", &HASH_A, t0()),
        other.claim_rest("k", &HASH_A, t0())
    );
    let outcomes = [a.unwrap(), b.unwrap()];
    let runs = outcomes
        .iter()
        .filter(|c| matches!(c, RestClaim::Run { .. }))
        .count();
    assert_eq!(runs, 1, "{outcomes:?}");
    assert!(outcomes.contains(&RestClaim::InProgress), "{outcomes:?}");
    assert_eq!(count(&db.pool).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn claim_rest_same_key_and_body_other_path_is_validation() {
    let db = test_db("rest_path").await;
    let body = br#"{"qty":1}"#;
    let dos = rest_request_hash("POST", "/v1/dos", "ops", body);
    let receipts = rest_request_hash("POST", "/v1/receipts", "ops", body);
    let RestClaim::Run { attempt_id } = db.svc.claim_rest("k", &dos, t0()).await.unwrap() else {
        panic!("expected Run");
    };
    let mut tx = db.tx().await;
    db.svc
        .finish(&mut tx, "k", attempt_id, result(201, r#"{"id":1}"#))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let before = row_text(&db.pool, "k").await;
    let err = db.svc.claim_rest("k", &receipts, t0()).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(row_text(&db.pool, "k").await, before);
    db.drop_schema().await;
}
