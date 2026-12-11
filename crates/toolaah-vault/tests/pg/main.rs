#![cfg(feature = "postgres")]
//! U2.00h M17 `pg` tests: `PgVaultStore`, `PgVaultLookup` and `PgVaultDelivery` on a fresh
//! schema of the `compose.test.yml` `db` profile, with sql/0001-0004 applied
//! (04-lld/12-delta-u2-00-split.md).
//!
//! Each test makes its own schema `u2_00h_<name>_<pid>` and drops it at the end. Without
//! `TOOLAAH_TEST_DB_URL` each test prints `SKIP pg: TOOLAAH_TEST_DB_URL unset` and returns.
//!
//! No conflict-path test: neither `VaultStore` nor `VaultLookup` updates a row, `vault` has no
//! unique key besides `id`, and `vault` is not in `contracts/sql/lock_order.txt`, so there is no
//! version or lock conflict to provoke.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake
// signatures trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod lookup;
mod port;
mod store;

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use toolaah_ports::Error;
use toolaah_types::VaultId;
use toolaah_vault::delivery::{PackSender, SendRequest};

/// sql/0001-0004: `vault` lives in 0004, which alters 0003's `receipt`.
const FILES: &[&str] = &[
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0003_trade_stock_alloc.sql",
    "0004_docs_vaults_templates.sql",
];

/// A per-test schema and a pool whose `search_path` is that schema.
pub struct TestDb {
    opts: PgConnectOptions,
    schema: String,
    pub pool: PgPool,
}

impl TestDb {
    /// Closes the pool and drops the schema.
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
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema, then sql/0001-0004; `None` (after
/// printing `SKIP pg`) when the variable is unset. Local copy of core-bin's `test_db`.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("u2_00h_{name}_{}", std::process::id());
    let base = PgConnectOptions::from_str(&url).unwrap();
    let mut c = PgConnection::connect_with(&base).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    c.close().await.unwrap();
    let opts = base.options([("search_path", schema.as_str())]);
    let mut c = PgConnection::connect_with(&opts).await.unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    for f in FILES {
        let sql = std::fs::read_to_string(dir.join(f)).unwrap();
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
    c.close().await.unwrap();
    // The test DB is shared by every job's DB tests; the 30 s default acquire times out under load.
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(600))
        .connect_with(opts.clone())
        .await
        .unwrap();
    Some(TestDb { opts, schema, pool })
}

/// Id of the seeded vault whose name ends with `suffix` (sql/0004 seed).
pub async fn seeded(pool: &PgPool, suffix: &str) -> VaultId {
    let id: i64 = sqlx::query_scalar("SELECT id FROM vault WHERE name LIKE '%' || $1")
        .bind(suffix)
        .fetch_one(pool)
        .await
        .unwrap();
    VaultId::new(id)
}

/// Adds a vault with `method` and `cfg` (JSON text) through plain bound SQL; returns its id.
pub async fn seed(pool: &PgPool, active: bool, method: Option<&str>, cfg: &str) -> VaultId {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO vault (name, delivery_method, method_cfg, active) \
         VALUES ($1, $2, $3::jsonb, $4) RETURNING id",
    )
    .bind("Seeded vault")
    .bind(method)
    .bind(cfg)
    .bind(active)
    .fetch_one(pool)
    .await
    .unwrap();
    VaultId::new(id)
}

/// An id no row has.
pub async fn unknown(pool: &PgPool) -> VaultId {
    let id: i64 = sqlx::query_scalar("SELECT coalesce(max(id), 0) + 1000 FROM vault")
        .fetch_one(pool)
        .await
        .unwrap();
    VaultId::new(id)
}

/// Sender that records every request. Local copy of `tests/delivery/main.rs` `FakeSender`.
#[derive(Clone, Default)]
pub struct FakeSender {
    calls: Arc<Mutex<Vec<SendRequest>>>,
}

impl FakeSender {
    pub fn calls(&self) -> Vec<SendRequest> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl PackSender for FakeSender {
    async fn send(&self, req: SendRequest) -> Result<(), Error> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(req);
        Ok(())
    }
}
