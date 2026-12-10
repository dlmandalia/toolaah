//! Test database, a test-only `Tx` over sqlx, a real-time clock and row seeds for the U2.00g suite.
//! Production uses `toolaah-db`'s `PgTx` and `toolaah-clock`; these exist only to drive the stores.
// Closures here yield `Result<_, Error>`; the Error shape is fixed (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::Arc;

use async_trait::async_trait;
use sha2::{Digest, Sha256};
use sqlx::postgres::{PgArguments, PgConnectOptions, PgPoolOptions};
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool, Postgres, Row, Transaction};
use toolaah_docs::docstore::Storage;
use toolaah_docs::pg::PgStorage;
use toolaah_ports::{Clock, Error, ErrorCode, IstDate, Mono, Param, Tx, UtcTime};

pub type Sha = [u8; 32];

pub fn sha(bytes: &[u8]) -> Sha {
    Sha256::digest(bytes).into()
}

/// Bytes of `len` that differ per `salt`, so different payloads hash differently.
pub fn payload(len: usize, salt: u8) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8 ^ salt).collect()
}

/// The `ErrorCode` of a failed result; panics on `Ok`.
pub fn code<T: std::fmt::Debug>(r: Result<T, Error>) -> ErrorCode {
    r.unwrap_err().code
}

/// Opens the test database or returns from the test after the `SKIP` line.
#[macro_export]
macro_rules! db {
    ($name:literal) => {
        match $crate::support::test_db($name).await {
            Some(db) => db,
            None => return,
        }
    };
}

/// A fresh schema with `contracts/sql` 0001-0004 and 0010 applied, and a pool on it.
pub struct TestDb {
    pub pool: PgPool,
    opts: PgConnectOptions,
    schema: String,
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema named per test and process, then the
/// migrations; `None` (after a `SKIP` line) when the variable is unset.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("u2_00g_{name}_{}", std::process::id());
    let base = PgConnectOptions::from_str(&url).unwrap();
    let mut c = PgConnection::connect_with(&base).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    let opts = base.options([("search_path", schema.as_str())]);
    let mut c = PgConnection::connect_with(&opts).await.unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    for f in [
        "0001_unit_commodity.sql",
        "0002_party.sql",
        "0003_trade_stock_alloc.sql",
        "0004_docs_vaults_templates.sql",
        "0010_event_ledger.sql",
    ] {
        let sql = std::fs::read_to_string(dir.join(f)).unwrap();
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(opts.clone())
        .await
        .unwrap();
    Some(TestDb { pool, opts, schema })
}

/// `asset` columns a test compares; `updated_at` as unix micros.
#[derive(Debug, PartialEq, Eq)]
pub struct AssetRow {
    pub size: i32,
    pub chunks: i32,
    pub mime: String,
    pub state: String,
    pub version: i32,
    pub updated_at: i64,
}

/// `doc_version` columns a test compares; `snapshot` as text, `updated_at` as unix micros.
#[derive(Debug, PartialEq, Eq)]
pub struct VersionRow {
    pub id: i64,
    pub asset_sha256: Vec<u8>,
    pub state: String,
    pub template_ver: i32,
    pub snapshot: String,
    pub supersedes_ver: Option<i32>,
    pub version: i32,
}

impl TestDb {
    /// Drops the schema; call at the end of every test.
    pub async fn drop_schema(self) {
        self.pool.close().await;
        let mut c = PgConnection::connect_with(&self.opts).await.unwrap();
        sqlx::raw_sql(AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS {} CASCADE",
            self.schema
        )))
        .execute(&mut c)
        .await
        .unwrap();
    }

    /// `PgStorage` on this schema, as the `Storage` seam (`Arc<PgStorage>` coerces).
    pub fn storage(&self) -> Arc<dyn Storage> {
        let storage: Arc<PgStorage> = Arc::new(PgStorage::new(self.pool.clone()));
        storage
    }

    /// A READ COMMITTED transaction on the pool as the `Tx` port; drop without `commit` rolls back.
    pub async fn tx(&self) -> Box<dyn Tx> {
        Box::new(TestPgTx(self.pool.begin().await.unwrap()))
    }

    pub async fn issuer(&self) -> i64 {
        sqlx::query_scalar(
            "insert into issuer (legal_co, gstin, fy_series) \
             values ('Test Co', '27AAAAA0000A1Z5', '2026-27') returning id",
        )
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// A `DO` doc with `current_ver`; returns its id.
    pub async fn doc(&self, current_ver: i32) -> i64 {
        sqlx::query_scalar("insert into doc (kind, current_ver) values ('DO', $1) returning id")
            .bind(current_ver)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    pub async fn asset(&self, sha: Sha, size: i32, chunks: i32, mime: &str, state: &str) {
        sqlx::query(
            "insert into asset (sha256, size, chunks, mime, state) values ($1, $2, $3, $4, $5)",
        )
        .bind(&sha[..])
        .bind(size)
        .bind(chunks)
        .bind(mime)
        .bind(state)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    pub async fn chunk(&self, sha: Sha, seq: i32, bytes: &[u8]) {
        sqlx::query("insert into asset_chunk (sha256, seq, bytes) values ($1, $2, $3)")
            .bind(&sha[..])
            .bind(seq)
            .bind(bytes)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    /// A `doc_version` row; returns its id.
    pub async fn version(&self, doc: i64, ver: i32, sha: Sha, state: &str) -> i64 {
        sqlx::query_scalar(
            "insert into doc_version (doc_id, ver, asset_sha256, state, template_ver, snapshot) \
             values ($1, $2, $3, $4, 1, '{\"seed\": true}'::jsonb) returning id",
        )
        .bind(doc)
        .bind(ver)
        .bind(&sha[..])
        .bind(state)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    pub async fn series(&self, issuer: i64, kind: &str, fy: &str, next_no: i32) {
        sqlx::query("insert into series (issuer_id, kind, fy, next_no) values ($1, $2, $3, $4)")
            .bind(issuer)
            .bind(kind)
            .bind(fy)
            .bind(next_no)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    /// `(next_no, version)` of the series row, or `None`.
    pub async fn series_row(&self, issuer: i64, kind: &str, fy: &str) -> Option<(i32, i32)> {
        sqlx::query_as(
            "select next_no, version from series where issuer_id = $1 and kind = $2 and fy = $3",
        )
        .bind(issuer)
        .bind(kind)
        .bind(fy)
        .fetch_optional(&self.pool)
        .await
        .unwrap()
    }

    pub async fn series_count(&self) -> i64 {
        sqlx::query_scalar("select count(*) from series")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    pub async fn asset_row(&self, sha: Sha) -> Option<AssetRow> {
        sqlx::query(
            "select size, chunks, mime, state, version, \
             (extract(epoch from updated_at) * 1000000)::bigint as at from asset where sha256 = $1",
        )
        .bind(&sha[..])
        .fetch_optional(&self.pool)
        .await
        .unwrap()
        .map(|r| AssetRow {
            size: r.get("size"),
            chunks: r.get("chunks"),
            mime: r.get("mime"),
            state: r.get("state"),
            version: r.get("version"),
            updated_at: r.get("at"),
        })
    }

    /// `(bytes, version)` of one chunk, or `None`.
    pub async fn chunk_row(&self, sha: Sha, seq: i32) -> Option<(Vec<u8>, i32)> {
        sqlx::query_as("select bytes, version from asset_chunk where sha256 = $1 and seq = $2")
            .bind(&sha[..])
            .bind(seq)
            .fetch_optional(&self.pool)
            .await
            .unwrap()
    }

    /// `(current_ver, version)` of the doc.
    pub async fn doc_row(&self, doc: i64) -> (i32, i32) {
        sqlx::query_as("select current_ver, version from doc where id = $1")
            .bind(doc)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    pub async fn version_count(&self) -> i64 {
        sqlx::query_scalar("select count(*) from doc_version")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    pub async fn version_row(&self, doc: i64, ver: i32) -> VersionRow {
        let r = sqlx::query(
            "select id, asset_sha256, state, template_ver, snapshot::text as snapshot, \
             supersedes_ver, version from doc_version where doc_id = $1 and ver = $2",
        )
        .bind(doc)
        .bind(ver)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        VersionRow {
            id: r.get("id"),
            asset_sha256: r.get("asset_sha256"),
            state: r.get("state"),
            template_ver: r.get("template_ver"),
            snapshot: r.get("snapshot"),
            supersedes_ver: r.get("supersedes_ver"),
            version: r.get("version"),
        }
    }
}

/// Test-only `Tx` over a sqlx transaction, like `toolaah-db/src/db/tx.rs`; drop without `commit`
/// rolls back.
pub struct TestPgTx(Transaction<'static, Postgres>);

fn bind<'q>(
    mut q: Query<'q, Postgres, PgArguments>,
    params: &[Param],
) -> Query<'q, Postgres, PgArguments> {
    for p in params {
        q = match *p {
            Param::I64(v) => q.bind(v),
            Param::Text(ref v) => q.bind(v.as_ref()),
            Param::Bool(v) => q.bind(v),
        };
    }
    q
}

fn internal(_: sqlx::Error) -> Error {
    Error::new(ErrorCode::Internal, "test db")
}

#[async_trait]
impl Tx for TestPgTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.0.commit().await.map_err(internal)
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        bind(sqlx::query(sql), params)
            .execute(&mut *self.0)
            .await
            .map(|r| r.rows_affected())
            .map_err(internal)
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        let row = bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.0)
            .await
            .map_err(internal)?;
        row.map(|r| r.try_get::<i64, _>(0).map_err(internal))
            .transpose()
    }
}

/// Real-time test clock on tokio's timer, like `toolaah-db/tests/db/main.rs`; production uses
/// `toolaah_clock::SystemClock`.
pub struct TestClock {
    origin: tokio::time::Instant,
}

impl TestClock {
    pub fn shared() -> Arc<dyn Clock> {
        Arc::new(TestClock {
            origin: tokio::time::Instant::now(),
        })
    }
}

impl Clock for TestClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(0)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(self.origin.elapsed())
    }

    fn sleep_until(&self, deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        let at = self.origin + deadline.as_duration();
        Box::pin(tokio::time::sleep_until(at))
    }
}
