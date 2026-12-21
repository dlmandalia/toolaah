//! Test-only harness, copied from `tests/carry_settle_ask/pg/support.rs` (`test_db`) and cut to
//! what this target needs: a fresh `cr197_m0213_<pid>` schema with every `contracts/sql/*.sql`
//! that sorts before `0213` applied in name order, owner connections on it, and `drop_schema`.

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};

/// Serialises the files that create or alter cluster-wide roles (0014, 0110) across tests and
/// concurrent runs; same key as the other raw-SQL harnesses.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";

/// A fresh schema on the test database with the migrations before 0213 applied, and a pool on it.
pub struct TestDb {
    pub pool: PgPool,
    schema: String,
    base: PgConnectOptions,
    opts: PgConnectOptions,
}

impl TestDb {
    /// A new owner connection whose `search_path` is the schema (its own `pg_temp`).
    pub async fn conn(&self) -> PgConnection {
        PgConnection::connect_with(&self.opts).await.unwrap()
    }

    /// Drops the schema; call at the end of a passing test.
    pub async fn drop_schema(self) {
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

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema, then every `contracts/sql/*.sql` before
/// `0213` in name order; `None` when it is unset. The URL's role must be able to apply the
/// migrations, i.e. the owner / superuser.
pub async fn test_db() -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("cr197_m0213_{}", std::process::id());
    let base = PgConnectOptions::from_str(&url).unwrap();
    let mut c = PgConnection::connect_with(&base).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    let opts = base.clone().options([("search_path", schema.as_str())]);
    let mut lock = PgConnection::connect_with(&base).await.unwrap();
    let mut c = PgConnection::connect_with(&opts).await.unwrap();
    for f in migrations_before_0213() {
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
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(600))
        .connect_with(opts.clone())
        .await
        .unwrap();
    Some(TestDb {
        pool,
        schema,
        base,
        opts,
    })
}

/// `contracts/sql/*.sql` whose file name sorts before `0213`, in name order.
pub fn migrations_before_0213() -> Vec<std::path::PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "sql"))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n < "0213")
        })
        .collect();
    files.sort();
    files
}
