#![cfg(feature = "pg-tests")]
//! U2.00j M21 Postgres `PgOutboxStore`, `PgHandoffStore` and (CR-137) `PgAwaitingPremium` against
//! the `compose.test.yml` `db` profile (contracts/sql/0003, 0011, 0012, 0013, 0020, 0202, 0203;
//! queue/store.rs, handoff/store.rs, scheduler/mod.rs).
//! Each test builds a fresh schema and drops it at the end. The target builds only with
//! `--features pg-tests`; then each test reads `TOOLAAH_TEST_PG_URL` (else `TOOLAAH_TEST_DB_URL`)
//! and fails when both are unset or the server cannot be reached (no skip). `TestTx` is a
//! test-only `Tx` over a sqlx txn with `lock_timeout` 1 s; seed rows are plain bound-parameter
//! statements on the pool.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on helpers returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod awaiting;
mod e2e;
mod handoff;
mod kinds;
mod lapse;
mod queue;

use std::str::FromStr;

use async_trait::async_trait;
use sqlx::postgres::{PgArguments, PgConnectOptions, PgPoolOptions};
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool, Postgres, Row, Transaction};
use toolaah_outbox::pg::PgOutboxStore;
use toolaah_ports::{Db, Error, ErrorCode, Param, Tx};
use toolaah_types::OutboxId;

/// `contracts/sql` files each test schema gets, in numeric order.
const SQL_FILES: &[&str] = &[
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0003_trade_stock_alloc.sql",
    "0011_msg_claim.sql",
    "0012_outbox.sql",
    "0013_setting_metric.sql",
    "0020_outbox_holding_lock.sql",
    "0202_party_contact.sql",
    "0203_outbox_gate.sql",
];

/// A fresh schema with `SQL_FILES` applied, a test pool on it, and an outbox pool of 2 connections
/// like `PgDb::outbox()` (its 1 s acquire timeout is left out: connecting to the shared test DB can
/// take longer under load).
pub struct TestDb {
    pub pool: PgPool,
    pub outbox_pool: PgPool,
    base: PgConnectOptions,
    schema: String,
}

impl TestDb {
    /// Closes both pools and drops the schema.
    pub async fn drop_schema(self) {
        self.outbox_pool.close().await;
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

    /// `PgOutboxStore` over the outbox pool.
    pub fn store(&self) -> PgOutboxStore {
        PgOutboxStore::new(self.outbox_pool.clone())
    }

    /// `PgOutboxStore` over the outbox pool, scoped to `kinds`.
    pub fn scoped(&self, kinds: &[&str]) -> PgOutboxStore {
        PgOutboxStore::for_kinds(self.outbox_pool.clone(), kinds).unwrap()
    }

    /// A `TestTx` from the test pool.
    pub async fn tx(&self) -> Box<dyn Tx> {
        TestTx::begin(&self.pool).await.unwrap()
    }

    /// A test `Db` whose txns are `TestTx`s on the test pool.
    pub fn db(&self) -> TestDbPort {
        TestDbPort {
            pool: self.pool.clone(),
        }
    }
}

/// The URL variable; `ALIAS_VAR` is read only when it is unset or empty.
const URL_VAR: &str = "TOOLAAH_TEST_PG_URL";
const ALIAS_VAR: &str = "TOOLAAH_TEST_DB_URL";

/// `TOOLAAH_TEST_PG_URL` else `TOOLAAH_TEST_DB_URL` (test code only), a new schema
/// `u2_00j_{name}_{pid}`, then `SQL_FILES`. Panics, naming `TOOLAAH_TEST_PG_URL`, when both are
/// unset, the URL is invalid or the connection fails; never returns `None` (the `Option` keeps the
/// callers' `let Some(db) = … else` unchanged).
pub async fn test_db(name: &str) -> Option<TestDb> {
    let url = [URL_VAR, ALIAS_VAR]
        .into_iter()
        .map(|v| std::env::var(v).unwrap_or_default())
        .find(|u| !u.is_empty())
        .unwrap_or_else(|| {
            panic!("{URL_VAR} (and {ALIAS_VAR}) is unset or empty: set it to a postgres:// URL")
        });
    let schema = format!("u2_00j_{name}_{}", std::process::id());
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
    let opts = base.clone().options([("search_path", schema.as_str())]);
    let mut c = PgConnection::connect_with(&opts).await.unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    for f in SQL_FILES {
        let sql = std::fs::read_to_string(dir.join(f)).unwrap();
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect_with(opts.clone())
        .await
        .unwrap();
    let outbox_pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(opts)
        .await
        .unwrap();
    Some(TestDb {
        pool,
        outbox_pool,
        base,
        schema,
    })
}

/// sqlx error to port error, as `toolaah-db/src/db/error.rs` maps it.
fn map(e: sqlx::Error) -> Error {
    let code = match &e {
        sqlx::Error::PoolTimedOut => ErrorCode::Busy,
        sqlx::Error::Database(db) => match db.code().as_deref() {
            Some("55P03") => ErrorCode::Busy,
            Some("40P01" | "40001") => ErrorCode::RetryExhausted,
            _ => ErrorCode::Internal,
        },
        _ => ErrorCode::Internal,
    };
    Error::new(code, format!("db: {e}"))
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
pub struct TestTx {
    tx: Transaction<'static, Postgres>,
}

impl TestTx {
    pub async fn begin(pool: &PgPool) -> Result<Box<dyn Tx>, Error> {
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

/// Test `Db` handing out `TestTx`s.
pub struct TestDbPort {
    pool: PgPool,
}

#[async_trait]
impl Db for TestDbPort {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        TestTx::begin(&self.pool).await
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// DB `now()` as unix microseconds.
pub async fn db_now(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT (extract(epoch FROM now()) * 1000000)::bigint")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// One stored `outbox` row; times are unix microseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub kind: String,
    pub payload: String,
    pub state: String,
    pub attempts: i32,
    pub due_at: i64,
    pub claim_until: Option<i64>,
    pub party_id: Option<i64>,
    pub gate_version: Option<i32>,
    pub dest_class: Option<String>,
    pub held_at: Option<i64>,
}

/// Row `id`, or `None`.
pub async fn stored(pool: &PgPool, id: OutboxId) -> Option<Stored> {
    let row = sqlx::query(
        "SELECT kind, payload::text, state, attempts, \
         (extract(epoch FROM due_at) * 1000000)::bigint, \
         (extract(epoch FROM claim_until) * 1000000)::bigint, \
         party_id, gate_version, dest_class, \
         (extract(epoch FROM held_at) * 1000000)::bigint \
         FROM outbox WHERE id = $1",
    )
    .bind(id.get())
    .fetch_optional(pool)
    .await
    .unwrap()?;
    Some(Stored {
        kind: row.get(0),
        payload: row.get(1),
        state: row.get(2),
        attempts: row.get(3),
        due_at: row.get(4),
        claim_until: row.get(5),
        party_id: row.get(6),
        gate_version: row.get(7),
        dest_class: row.get(8),
        held_at: row.get(9),
    })
}

/// Row `id`, which must exist.
pub async fn must(pool: &PgPool, id: OutboxId) -> Stored {
    stored(pool, id).await.unwrap()
}

/// Row `id`'s `xmax`: `0` while no txn has updated, deleted or row-locked it.
pub async fn xmax(pool: &PgPool, id: OutboxId) -> String {
    sqlx::query_scalar("SELECT xmax::text FROM outbox WHERE id = $1")
        .bind(id.get())
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Rows in `outbox`.
pub async fn count(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM outbox")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Inserts a `wa_reply` row in `state` with `due_at = now() + due_micros` and `claim_until =
/// now() + until_micros` when given.
pub async fn seed(
    pool: &PgPool,
    state: &str,
    due_micros: i64,
    until_micros: Option<i64>,
) -> OutboxId {
    seed_kind(pool, "wa_reply", state, due_micros, until_micros).await
}

/// `seed` with the row's `kind`.
pub async fn seed_kind(
    pool: &PgPool,
    kind: &str,
    state: &str,
    due_micros: i64,
    until_micros: Option<i64>,
) -> OutboxId {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO outbox (kind, payload, state, due_at, claim_until) \
         VALUES ($1, '{\"n\":1}', $2, now() + $3 * interval '1 microsecond', \
         now() + $4 * interval '1 microsecond') RETURNING id",
    )
    .bind(kind)
    .bind(state)
    .bind(due_micros)
    .bind(until_micros)
    .fetch_one(pool)
    .await
    .unwrap();
    OutboxId::new(id)
}

/// Inserts a `HELD_GATED` row with `held_at` at unix micros `held_at`.
pub async fn seed_held(pool: &PgPool, held_at: i64) -> OutboxId {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO outbox (kind, payload, state, dest_class, held_at) \
         VALUES ('wa_reply', '{}', 'HELD_GATED', 'wa_jid', \
         to_timestamp(0) + $1 * interval '1 microsecond') RETURNING id",
    )
    .bind(held_at)
    .fetch_one(pool)
    .await
    .unwrap();
    OutboxId::new(id)
}

/// Runs a bound-free seed statement.
pub async fn exec(pool: &PgPool, sql: &'static str) {
    sqlx::query(sql).execute(pool).await.unwrap();
}

/// Opens a txn on `pool` that holds row `id` of `outbox` FOR UPDATE until dropped.
pub async fn hold_outbox(pool: &PgPool, id: OutboxId) -> Transaction<'static, Postgres> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM outbox WHERE id = $1 FOR UPDATE")
        .bind(id.get())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx
}

/// Asserts `err` is `code`.
pub fn assert_code(r: Result<impl std::fmt::Debug, Error>, code: ErrorCode) -> Error {
    let err = r.unwrap_err();
    assert_eq!(err.code, code, "{err:?}");
    err
}
