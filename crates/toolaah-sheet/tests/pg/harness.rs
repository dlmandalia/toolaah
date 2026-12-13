//! Test database harness (copied from `toolaah-asks/tests/pg/harness.rs`) and plain bound writes
//! and reads of `event` and `ledger_head`.

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::str::FromStr;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};

/// The `contracts/sql` files the `event` and `ledger_head` tables need.
pub const FILES: &[&str] = &["0010_event_ledger.sql"];

/// A fresh schema on the test database and a pool whose connections use it.
pub struct TestDb {
    pub url: String,
    pub opts: PgConnectOptions,
    pub schema: String,
    pub pool: PgPool,
}

/// One `event` row to insert; `None` is SQL NULL.
pub struct NewEvent<'a> {
    pub seq: i64,
    pub at: &'a str,
    pub actor: &'a str,
    pub source: &'a str,
    pub action: &'a str,
    pub object_type: &'a str,
    pub object_id: &'a str,
    pub version: i32,
    pub msg_id: Option<&'a str>,
    pub reverses_seq: Option<i64>,
    pub before: Option<&'a str>,
    pub after: Option<&'a str>,
}

impl TestDb {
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

    /// A second pool on this schema whose sessions run `SET TIME ZONE` `zone` on connect (sqlx
    /// itself starts every session in UTC).
    pub async fn pool_in_zone(&self, zone: &'static str) -> PgPool {
        PgPoolOptions::new()
            .max_connections(2)
            .after_connect(move |c, _| {
                Box::pin(async move {
                    sqlx::query("SELECT set_config('TimeZone', $1, false)")
                        .bind(zone)
                        .execute(c)
                        .await?;
                    Ok(())
                })
            })
            .connect_with(self.opts.clone())
            .await
            .unwrap()
    }

    /// Inserts one event with fixed 32-byte zero hashes.
    pub async fn insert_event(&self, e: &NewEvent<'_>) {
        sqlx::query(
            "INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, \
             object_id, before, after, version, msg_id, reverses_seq) VALUES ($1, \
             decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), $2::timestamptz, \
             $3, $4, $5, $6, $7, $8::jsonb, $9::jsonb, $10, $11, $12)",
        )
        .bind(e.seq)
        .bind(e.at)
        .bind(e.actor)
        .bind(e.source)
        .bind(e.action)
        .bind(e.object_type)
        .bind(e.object_id)
        .bind(e.before)
        .bind(e.after)
        .bind(e.version)
        .bind(e.msg_id)
        .bind(e.reverses_seq)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    pub async fn event_count(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM event")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    /// Every `ledger_head` row as `(id, last_seq, last_hash)`.
    pub async fn ledger_head(&self) -> Vec<(i32, i64, Vec<u8>)> {
        sqlx::query_as("SELECT id, last_seq, last_hash FROM ledger_head ORDER BY id")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema `cr131_<name>_<pid>` and [`FILES`];
/// `None` (after printing the SKIP line) when the variable is unset.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("cr131_{name}_{}", std::process::id());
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
    for f in FILES {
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
    Some(TestDb {
        url,
        opts,
        schema,
        pool,
    })
}
