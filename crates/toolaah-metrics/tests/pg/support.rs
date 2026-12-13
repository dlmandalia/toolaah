//! Test database for the CR-132 suite: a schema per test, with or without sql/0013 applied.

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::str::FromStr;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};

/// Opens the test database with sql/0013 applied, or returns from the test after the `SKIP` line.
#[macro_export]
macro_rules! db {
    ($name:literal) => {
        $crate::db!($name, true)
    };
    ($name:literal, $apply:expr) => {
        match $crate::support::test_db($name, $apply).await {
            Some(db) => db,
            None => return,
        }
    };
}

/// A fresh schema and a pool on it.
pub struct TestDb {
    pub pool: PgPool,
    /// `TOOLAAH_TEST_DB_URL`, so a test can check it never leaks into an error.
    pub url: String,
    opts: PgConnectOptions,
    schema: String,
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema named per test and process, then
/// `contracts/sql/0013_setting_metric.sql` when `apply`; `None` (after a `SKIP` line) when the
/// variable is unset.
pub async fn test_db(name: &str, apply: bool) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("cr132_{name}_{}", std::process::id());
    let base = PgConnectOptions::from_str(&url).unwrap();
    let mut c = PgConnection::connect_with(&base).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    let opts = base.options([("search_path", schema.as_str())]);
    if apply {
        let mut c = PgConnection::connect_with(&opts).await.unwrap();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts/sql/0013_setting_metric.sql");
        let sql = std::fs::read_to_string(path).unwrap();
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(opts.clone())
        .await
        .unwrap();
    Some(TestDb {
        pool,
        url,
        opts,
        schema,
    })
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

    /// The DB `now()` as unix micros.
    pub async fn now_micros(&self) -> i64 {
        sqlx::query_scalar("select (extract(epoch from now()) * 1000000)::bigint")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    /// `select count(*) from <table>`; `table` is a test literal.
    pub async fn count(&self, table: &'static str) -> i64 {
        sqlx::query_scalar(AssertSqlSafe(format!("select count(*) from {table}")))
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}
