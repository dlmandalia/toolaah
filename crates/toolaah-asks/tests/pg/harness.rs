//! Test database harness (copied from `toolaah-do/tests/pg/harness.rs`) and plain bound reads.

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::str::FromStr;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use toolaah_asks::pg::PgAskStore;
use toolaah_types::IssuerId;

/// The `contracts/sql` files the `ask` and `series` tables need, in numeric order.
pub const FILES: &[&str] = &[
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0003_trade_stock_alloc.sql",
    "0004_docs_vaults_templates.sql",
    "0005_ask.sql",
    "0006_domain_indexes.sql",
    "0210_carry_settle_ask.sql",
];

/// The FY expression of `toolaah-delivery`'s `ASK_SERIES_*_SQL`, used to seed and read the row.
pub const DELIVERY_FY: &str = "to_char((now() AT TIME ZONE 'Asia/Kolkata') - interval '3 months', 'YY') || '-' || to_char((now() AT TIME ZONE 'Asia/Kolkata') + interval '9 months', 'YY')";

/// A fresh schema on the test database, a pool whose connections use it and the seeded issuer.
pub struct TestDb {
    pub opts: PgConnectOptions,
    pub schema: String,
    pub pool: PgPool,
    pub issuer: i64,
}

/// One `ask` row as the store left it.
#[derive(Debug, PartialEq, Eq)]
pub struct AskRow {
    pub q_no: String,
    pub kind: String,
    pub chat_jid: String,
    pub payload: String,
    pub state: String,
    pub answer: Option<String>,
    pub answered_by: Option<String>,
    pub claim_key: Option<String>,
    pub version: i32,
    pub updated_at: String,
}

/// The `ask` columns [`TestDb::ask`] selects, in order.
type AskTuple = (
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    i32,
    String,
);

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

    /// The store under test over this schema and the seeded issuer.
    pub fn store(&self) -> PgAskStore {
        PgAskStore::new(self.pool.clone(), IssuerId::new(self.issuer))
    }

    pub async fn ask_count(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM ask")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    /// `ask` row `id` with jsonb as canonical text.
    pub async fn ask(&self, id: i64) -> AskRow {
        let r: AskTuple = sqlx::query_as(
            "SELECT q_no, kind, chat_jid, payload::text, state, answer::text, answered_by, \
             claim_key, version, updated_at::text FROM ask WHERE id = $1",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        AskRow {
            q_no: r.0,
            kind: r.1,
            chat_jid: r.2,
            payload: r.3,
            state: r.4,
            answer: r.5,
            answered_by: r.6,
            claim_key: r.7,
            version: r.8,
            updated_at: r.9,
        }
    }

    /// Whether `ask.<column>` of `id` is jsonb-equal to `json`.
    pub async fn json_eq(&self, id: i64, answer: bool, json: &str) -> bool {
        let sql = if answer {
            "SELECT answer = $2::jsonb FROM ask WHERE id = $1"
        } else {
            "SELECT payload = $2::jsonb FROM ask WHERE id = $1"
        };
        sqlx::query_scalar(sql)
            .bind(id)
            .bind(json)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    pub async fn set_state(&self, id: i64, state: &str) {
        sqlx::query("UPDATE ask SET state = $2 WHERE id = $1")
            .bind(id)
            .bind(state)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    /// `(fy, next_no)` of every ASK series row.
    pub async fn ask_series(&self) -> Vec<(String, i32)> {
        sqlx::query_as("SELECT fy, next_no FROM series WHERE kind = 'ASK' ORDER BY id")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    /// The current IST FY by the delivery expression.
    pub async fn delivery_fy(&self) -> String {
        sqlx::query_scalar(AssertSqlSafe(format!("SELECT {DELIVERY_FY}")))
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    /// The ASK series row of the seeded issuer and the current FY at `next_no`.
    pub async fn seed_ask_series(&self, next_no: i32) {
        sqlx::query(AssertSqlSafe(format!(
            "INSERT INTO series (issuer_id, kind, fy, next_no) VALUES ($1, 'ASK', {DELIVERY_FY}, $2)"
        )))
        .bind(self.issuer)
        .bind(next_no)
        .execute(&self.pool)
        .await
        .unwrap();
    }
}

async fn seed_issuer(pool: &PgPool) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO issuer (legal_co, gstin, fy_series) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind("Trade Co")
    .bind("24AAAAA0000A1Z5")
    .bind("26-27")
    .fetch_one(pool)
    .await
    .unwrap()
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema `cr068_<name>_<pid>`, [`FILES`] and one
/// issuer; `None` (after printing the SKIP line) when the variable is unset.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("cr068_{name}_{}", std::process::id());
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
    let issuer = seed_issuer(&pool).await;
    Some(TestDb {
        opts,
        schema,
        pool,
        issuer,
    })
}
