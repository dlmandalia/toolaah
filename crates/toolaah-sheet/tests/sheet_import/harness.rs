//! Test database harness for CR-208 (the `tests/pg/harness.rs` pattern, with every
//! `contracts/sql/*.sql` applied in name order) and the table snapshot the tests compare.

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::str::FromStr;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};

/// Serialises the files that create or alter cluster-wide roles (0014, 0110); same key as the
/// other raw-SQL harnesses.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";
/// Serialises the schema drops.
const DROP_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_drop'))";

/// The tables the importer reads or writes, counted by [`TestDb::snapshot`].
pub const TABLES: [&str; 12] = [
    "legal_entity",
    "party",
    "party_role",
    "party_alias",
    "party_contact",
    "party_send_switch",
    "vault",
    "template",
    "trade",
    "event",
    "sheet_import_row",
    "sheet_old_excess_note",
];

/// A fresh schema on the test database and a pool whose connections use it.
pub struct TestDb {
    /// The test URL with `search_path` set to the schema, for the importer's `PgDb`.
    pub url: String,
    pub opts: PgConnectOptions,
    pub schema: String,
    pub pool: PgPool,
}

/// Row counts of [`TABLES`] and `ledger_head.last_seq`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub counts: Vec<(&'static str, i64)>,
    pub last_seq: i64,
}

impl Snapshot {
    /// The count of `table`.
    pub fn get(&self, table: &str) -> i64 {
        self.counts
            .iter()
            .find(|(t, _)| *t == table)
            .map(|(_, n)| *n)
            .unwrap()
    }

    /// Per-table differences `self - before`.
    pub fn delta(&self, before: &Snapshot) -> Vec<(&'static str, i64)> {
        self.counts
            .iter()
            .map(|(t, n)| (*t, n - before.get(t)))
            .collect()
    }
}

impl TestDb {
    pub async fn drop_schema(self) {
        self.pool.close().await;
        let mut c = PgConnection::connect_with(&self.opts).await.unwrap();
        // The session lock is released when `c` closes.
        sqlx::raw_sql(DROP_LOCK).execute(&mut c).await.unwrap();
        sqlx::raw_sql(AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS {} CASCADE",
            self.schema
        )))
        .execute(&mut c)
        .await
        .unwrap();
    }

    pub async fn snapshot(&self) -> Snapshot {
        let mut counts = Vec::new();
        for t in TABLES {
            let n: i64 = sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM {t}")))
                .fetch_one(&self.pool)
                .await
                .unwrap();
            counts.push((t, n));
        }
        let last_seq = sqlx::query_scalar("SELECT last_seq FROM ledger_head WHERE id = 1")
            .fetch_one(&self.pool)
            .await
            .unwrap();
        Snapshot { counts, last_seq }
    }
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema `cr208_<name>_<pid>` and every
/// `contracts/sql/*.sql` in name order; `None` (after printing the SKIP line) when the variable
/// is unset. The URL's role must be able to apply the migrations (the owner / superuser).
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("cr208_{name}_{}", std::process::id());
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
            panic!("apply {}: {e}", f.display());
        }
    }
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(opts.clone())
        .await
        .unwrap();
    let sep = if url.contains('?') { '&' } else { '?' };
    Some(TestDb {
        url: format!("{url}{sep}options=-c%20search_path%3D{schema}"),
        opts,
        schema,
        pool,
    })
}
