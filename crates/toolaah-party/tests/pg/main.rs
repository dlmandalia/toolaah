#![cfg(feature = "postgres")]
//! U2.00a M05 Postgres stores, `PgJidReader` and `PgPartyService` against the `compose.test.yml`
//! `db` profile (contracts/sql/0002_party.sql, 0202_party_contact.sql). Each test builds a fresh
//! schema and drops it at the end; without `TOOLAAH_TEST_DB_URL` each test prints `SKIP pg` and
//! returns. Seed rows are plain bound-parameter `INSERT`s.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on helpers returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod contacts;
mod contacts_normalize;
mod injection;
mod jid;
mod numbers;
mod party_store;
mod send_switch;
mod service;

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::str::FromStr;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use toolaah_ports::{Error, ErrorCode, Source, WriteCtx};
use toolaah_types::{LegalEntityId, PartyId};

/// A fresh schema on the test database with 0002 and 0202 applied, and a pool on it.
pub struct TestDb {
    pub pool: PgPool,
    base: PgConnectOptions,
    schema: String,
}

impl TestDb {
    /// Closes the pool and drops the schema.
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

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema `u2_00a_{name}_{pid}`, then 0002 and 0202
/// from `contracts/sql`; `None` (after printing `SKIP pg`) when the variable is unset. Copies
/// `crates/toolaah-core-bin/tests/common/mod.rs` `test_db`.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("u2_00a_{name}_{}", std::process::id());
    let base = PgConnectOptions::from_str(&url).unwrap();
    let mut c = PgConnection::connect_with(&base).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    let opts = base.clone().options([("search_path", schema.as_str())]);
    let mut c = PgConnection::connect_with(&opts).await.unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    for f in ["0002_party.sql", "0202_party_contact.sql"] {
        let sql = std::fs::read_to_string(dir.join(f)).unwrap();
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(opts)
        .await
        .unwrap();
    Some(TestDb { pool, base, schema })
}

pub fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

/// Inserts a `legal_entity` row.
pub async fn seed_le(pool: &PgPool, name: &str) -> LegalEntityId {
    let id: i64 =
        sqlx::query_scalar("INSERT INTO legal_entity (name, gstin) VALUES ($1, $2) RETURNING id")
            .bind(name)
            .bind("27AAAAA0000A1Z5")
            .fetch_one(pool)
            .await
            .unwrap();
    LegalEntityId::new(id)
}

/// Inserts a `party` row at version 1 with the column default `tds_rate_bp`, and no roles.
pub async fn seed_party(pool: &PgPool, code: &str, le: LegalEntityId) -> PartyId {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(code)
    .bind(format!("{code} Ltd"))
    .bind(le.get())
    .fetch_one(pool)
    .await
    .unwrap();
    PartyId::new(id)
}

/// Inserts one `party_role` row.
pub async fn seed_role(pool: &PgPool, id: PartyId, role: &str) {
    sqlx::query("INSERT INTO party_role (party_id, role) VALUES ($1, $2)")
        .bind(id.get())
        .bind(role)
        .execute(pool)
        .await
        .unwrap();
}

/// Stored `party.version` of `id`.
pub async fn version_of(pool: &PgPool, id: PartyId) -> i32 {
    sqlx::query_scalar("SELECT version FROM party WHERE id = $1")
        .bind(id.get())
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Rows of child table `table` (or `party` itself by `id`) that belong to party `id`.
pub async fn rows_of(pool: &PgPool, table: &str, id: PartyId) -> i64 {
    let sql = match table {
        "party" => "SELECT count(*) FROM party WHERE id = $1",
        "party_role" => "SELECT count(*) FROM party_role WHERE party_id = $1",
        "party_alias" => "SELECT count(*) FROM party_alias WHERE party_id = $1",
        "party_number" => "SELECT count(*) FROM party_number WHERE party_id = $1",
        "party_gst_co" => "SELECT count(*) FROM party_gst_co WHERE party_id = $1",
        "party_contact" => "SELECT count(*) FROM party_contact WHERE party_id = $1",
        "party_send_switch" => "SELECT count(*) FROM party_send_switch WHERE party_id = $1",
        other => panic!("no count query for {other}"),
    };
    sqlx::query_scalar(sql)
        .bind(id.get())
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Asserts `err` is `code` and, when given, carries the field error `(path, rule)`.
pub fn assert_err(err: &Error, code: ErrorCode, field: Option<(&str, &str)>) {
    assert_eq!(err.code, code, "{err:?}");
    if let Some((path, rule)) = field {
        assert!(
            err.fields.iter().any(|f| f.path == path && f.rule == rule),
            "expected field {path}/{rule} in {err:?}"
        );
    }
}
