//! Test database harness (copied from `toolaah-core-bin/tests/common/mod.rs` `test_db`) and plain
//! bound seed inserts.

use std::str::FromStr;
use std::sync::atomic::{AtomicI32, Ordering};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};

/// The `contracts/sql` files these tables need, in numeric order (0200 needs `ask` from 0005).
pub const FILES: &[&str] = &[
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0003_trade_stock_alloc.sql",
    "0004_docs_vaults_templates.sql",
    "0005_ask.sql",
    "0006_domain_indexes.sql",
    "0200_note.sql",
    "0201_do_number.sql",
];

/// A fresh schema on the test database and a pool whose connections use it.
pub struct TestDb {
    pub opts: PgConnectOptions,
    pub schema: String,
    pub pool: PgPool,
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

    /// `select count(*) from <table>` for the three DO tables.
    pub async fn counts(&self) -> (i64, i64, i64) {
        let doc: i64 = sqlx::query_scalar("SELECT count(*) FROM doc")
            .fetch_one(&self.pool)
            .await
            .unwrap();
        let ver: i64 = sqlx::query_scalar("SELECT count(*) FROM doc_version")
            .fetch_one(&self.pool)
            .await
            .unwrap();
        let num: i64 = sqlx::query_scalar("SELECT count(*) FROM do_number")
            .fetch_one(&self.pool)
            .await
            .unwrap();
        (doc, ver, num)
    }

    /// `doc.version` of every doc, by id.
    pub async fn doc_versions(&self) -> Vec<(i64, i32)> {
        sqlx::query_as("SELECT id, version FROM doc ORDER BY id")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    /// Counts plus every `doc.version`: equal before and after an error path means nothing was written.
    pub async fn snapshot(&self) -> ((i64, i64, i64), Vec<(i64, i32)>) {
        (self.counts().await, self.doc_versions().await)
    }

    pub async fn seed_issuer(&self) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO issuer (legal_co, gstin, fy_series) VALUES ($1, $2, $3) RETURNING id",
        )
        .bind("Trade Co")
        .bind("24AAAAA0000A1Z5")
        .bind("26-27")
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    pub async fn seed_party(&self) -> i64 {
        let n = next();
        let le: i64 = sqlx::query_scalar(
            "INSERT INTO legal_entity (name, gstin) VALUES ($1, $2) RETURNING id",
        )
        .bind(format!("LE {n}"))
        .bind("24BBBBB0000B1Z5")
        .fetch_one(&self.pool)
        .await
        .unwrap();
        sqlx::query_scalar(
            "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $2, $3) RETURNING id",
        )
        .bind(format!("P{n}"))
        .bind(format!("Party {n}"))
        .bind(le)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// A FIXED_MCX silver trade with the given price state and `tax_profile` JSON text.
    pub async fn seed_trade(&self, party: i64, price_state: &str, tax_profile: &str) -> i64 {
        let n = next();
        sqlx::query_scalar(
            "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
             premium_paise, mcx_paise, tax_profile, price_state, serial, ref, source, trade_day) \
             VALUES ('sell', 'normal', 'FIXED_MCX', $1, 1, 300000, 1500, 9000000, $2::jsonb, $3, \
             $4, $5, 'ui', DATE '2026-12-05') RETURNING id",
        )
        .bind(party)
        .bind(tax_profile)
        .bind(price_state)
        .bind(n)
        .bind(format!("T{n}"))
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    pub async fn void_trade(&self, id: i64) {
        sqlx::query("UPDATE trade SET void = true WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    /// A bar of `weight` allotted to `trade` with allocation `state`; returns the bar id.
    pub async fn seed_alloc(&self, trade: i64, weight: i64, state: &str) -> i64 {
        let n = next();
        let receipt: i64 = sqlx::query_scalar(
            "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
        )
        .bind(trade)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        let bar: i64 = sqlx::query_scalar(
            "INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id) VALUES (1, $1, 1, $2, $3) \
             RETURNING id",
        )
        .bind(format!("L{n}"))
        .bind(weight)
        .bind(receipt)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO allocation (bar_id, trade_id, state, delivery_date) \
             VALUES ($1, $2, $3, DATE '2026-12-06')",
        )
        .bind(bar)
        .bind(trade)
        .bind(state)
        .execute(&self.pool)
        .await
        .unwrap();
        bar
    }

    /// A doc of `kind` at v1 in `state`, on a one-chunk asset; returns the doc id.
    pub async fn seed_doc(&self, kind: &str, state: &str) -> i64 {
        let body = format!("{{\"seed\":{}}}", next());
        sqlx::query(
            "INSERT INTO asset (sha256, size, chunks, mime, state) \
             VALUES (sha256(convert_to($1, 'UTF8')), octet_length($1), 1, 'application/json', 'COMPLETE')",
        )
        .bind(&body)
        .execute(&self.pool)
        .await
        .unwrap();
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO doc (kind, vault_id, current_ver) VALUES ($1, 1, 1) RETURNING id",
        )
        .bind(kind)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO doc_version (doc_id, ver, asset_sha256, state, template_ver, snapshot) \
             VALUES ($1, 1, sha256(convert_to($2, 'UTF8')), $3, 0, $2::jsonb)",
        )
        .bind(id)
        .bind(&body)
        .bind(state)
        .execute(&self.pool)
        .await
        .unwrap();
        id
    }

    /// `doc_version.state` of `(doc, ver)`.
    pub async fn version_state(&self, doc: i64, ver: i32) -> String {
        sqlx::query_scalar("SELECT state FROM doc_version WHERE doc_id = $1 AND ver = $2")
            .bind(doc)
            .bind(ver)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

/// A process-unique counter for serials, refs, lots and codes.
fn next() -> i32 {
    static N: AtomicI32 = AtomicI32::new(1);
    N.fetch_add(1, Ordering::Relaxed)
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema `u2_00f_<name>_<pid>`, then [`FILES`];
/// `None` (after printing the SKIP line) when the variable is unset.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        println!("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("u2_00f_{name}_{}", std::process::id());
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
    Some(TestDb { opts, schema, pool })
}
