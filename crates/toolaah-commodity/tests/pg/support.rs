//! Test-only harness, copied from `toolaah-delivery`'s `tests/carry_settle_ask/pg/support.rs` and cut
//! to what the loader tests need: a fresh schema per test with every migration applied (or none),
//! and a pool on it.

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::str::FromStr;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};

/// Serialises the files that create or alter cluster-wide roles (0014, 0110) across tests and
/// concurrent runs; same key as the other raw-SQL harnesses.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";

/// A fresh schema on the test database and connect options whose `search_path` is that schema.
pub struct TestSchema {
    pub opts: PgConnectOptions,
    schema: String,
    base: PgConnectOptions,
}

impl TestSchema {
    /// An eager pool on the schema.
    pub async fn pool(&self) -> PgPool {
        PgPoolOptions::new()
            .max_connections(4)
            .connect_with(self.opts.clone())
            .await
            .unwrap()
    }

    /// Applies every `contracts/sql/*.sql` in name order to the schema.
    pub async fn migrate(&self) {
        let mut lock = PgConnection::connect_with(&self.base).await.unwrap();
        let mut c = PgConnection::connect_with(&self.opts).await.unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "sql"))
            .collect();
        files.sort();
        for f in files {
            let sql = std::fs::read_to_string(&f).unwrap();
            let lower = sql.to_lowercase();
            let roles = lower.contains("create role") || lower.contains("alter role");
            if roles {
                sqlx::raw_sql(APPLY_LOCK).execute(&mut lock).await.unwrap();
            }
            let applied = sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut c).await;
            if roles {
                sqlx::raw_sql(APPLY_UNLOCK)
                    .execute(&mut lock)
                    .await
                    .unwrap();
            }
            if let Err(e) = applied {
                panic!(
                    "apply {}: {e} (TOOLAAH_TEST_DB_URL must name the migration owner role)",
                    f.display()
                );
            }
        }
    }

    /// Drops the schema; call at the end of a passing test.
    pub async fn drop_schema(self, pool: PgPool) {
        pool.close().await;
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

/// `TOOLAAH_TEST_DB_URL` (test code only) and a new, empty schema named per test and process;
/// `None` (after a `SKIP` line) when the variable is unset.
pub async fn empty_schema(name: &str) -> Option<TestSchema> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip(&format!("SKIP pg::{name}: TOOLAAH_TEST_DB_URL unset"));
        return None;
    };
    let schema = format!("cr085_{name}_{}", std::process::id());
    let base = PgConnectOptions::from_str(&url).unwrap();
    let mut c = PgConnection::connect_with(&base).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    let opts = base.clone().options([("search_path", schema.as_str())]);
    Some(TestSchema { opts, schema, base })
}

/// [`empty_schema`] with every migration applied.
pub async fn test_db(name: &str) -> Option<TestSchema> {
    let db = empty_schema(name).await?;
    db.migrate().await;
    Some(db)
}

/// The id of the `commodity` row with `code`.
pub async fn commodity_id(pool: &PgPool, code: &str) -> i64 {
    sqlx::query_scalar("select id from commodity where code = $1")
        .bind(code)
        .fetch_one(pool)
        .await
        .unwrap()
}
