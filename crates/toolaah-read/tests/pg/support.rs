//! Test database and seeds for the CR-056 suite. The `test_db` shape follows
//! `crates/toolaah-party/tests/pg/main.rs`.

use std::str::FromStr;
use std::sync::{Arc, Mutex};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use toolaah_read::pending_delivery::{Entry, GroupRow, ReportAudit};

/// The files `REPORT_SQL`, `trade_delivery_v` (0209 over `ask`, 0210 kind) and `party_contact`
/// need, in file-name order. 0014 (cluster-wide roles) is not among them.
const SQL: &[&str] = &[
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0003_trade_stock_alloc.sql",
    "0005_ask.sql",
    "0202_party_contact.sql",
    "0209_trade_delivery_closed_short.sql",
    "0210_carry_settle_ask.sql",
];

/// A fresh schema with [`SQL`] applied and the `dest_jid` fixture, and a pool on it.
pub struct TestDb {
    pub pool: PgPool,
    opts: PgConnectOptions,
    base: PgConnectOptions,
    schema: String,
}

impl TestDb {
    /// Another pool on this schema with at most `max` connections.
    pub async fn pool(&self, max: u32) -> PgPool {
        PgPoolOptions::new()
            .max_connections(max)
            .connect_with(self.opts.clone())
            .await
            .unwrap()
    }

    /// A plain connection on this schema, outside any pool.
    pub async fn conn(&self) -> PgConnection {
        PgConnection::connect_with(&self.opts).await.unwrap()
    }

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

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema `cr_056_{name}_{pid}`, then [`SQL`] and
/// the `dest_jid` fixture; `None` (after printing `SKIP pg`) when the variable is unset or empty.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        println!("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("cr_056_{name}_{}", std::process::id());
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
    for f in SQL {
        let sql = std::fs::read_to_string(dir.join(f)).unwrap();
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
    // Fixture: `dest_jid` with the DDL of crates/toolaah-party/tests/pg/jid.rs (04-lld/09-delta-v048-data.md §1).
    sqlx::query(
        "CREATE TABLE dest_jid (\
           jid text PRIMARY KEY, \
           class text NOT NULL CHECK (class IN ('lks_group','dipen_admin')), \
           allowlist_version int NOT NULL CHECK (allowlist_version >= 1))",
    )
    .execute(&mut c)
    .await
    .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(opts.clone())
        .await
        .unwrap();
    Some(TestDb {
        pool,
        opts,
        base,
        schema,
    })
}

/// `commodity.id` of `code` (0001 seeds silver and gold).
pub async fn commodity(pool: &PgPool, code: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM commodity WHERE code = $1")
        .bind(code)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// A `party` row under a new legal entity.
pub async fn seed_party(pool: &PgPool, code: &str) -> i64 {
    let le: i64 =
        sqlx::query_scalar("INSERT INTO legal_entity (name, gstin) VALUES ($1, $2) RETURNING id")
            .bind(code)
            .bind("27AAAAA0000A1Z5")
            .fetch_one(pool)
            .await
            .unwrap();
    sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(code)
    .bind(code)
    .bind(le)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// One trade to insert.
pub struct NewTrade<'a> {
    pub party: i64,
    pub side: &'a str,
    pub trade_type: &'a str,
    pub commodity: i64,
    pub qty: i64,
    pub promised: Option<&'a str>,
    pub serial: i32,
    pub reference: &'a str,
    pub void: bool,
}

/// Inserts `t`; returns its id.
pub async fn seed_trade(pool: &PgPool, t: NewTrade<'_>) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         tax_profile, promised_date, price_state, serial, ref, source, trade_day, void) \
         VALUES ($1, $2, 'FIXED_MCX', $3, $4, $5, '{}'::jsonb, $6::date, 'OPEN_UNPRICED', $7, $8, \
         'ui', date '2026-12-05', $9) RETURNING id",
    )
    .bind(t.side)
    .bind(t.trade_type)
    .bind(t.party)
    .bind(t.commodity)
    .bind(t.qty)
    .bind(t.promised)
    .bind(t.serial)
    .bind(t.reference)
    .bind(t.void)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// A receipt, one bar of `weight` and a `RELEASED` allocation of it to `trade` (delivered).
pub async fn seed_delivery(pool: &PgPool, trade: i64, commodity: i64, weight: i64) {
    let receipt: i64 = sqlx::query_scalar(
        "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
    )
    .bind(trade)
    .fetch_one(pool)
    .await
    .unwrap();
    let bar: i64 = sqlx::query_scalar(
        "INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id) \
         VALUES ($1, 'L1', 1, $2, $3) RETURNING id",
    )
    .bind(commodity)
    .bind(weight)
    .bind(receipt)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO allocation (bar_id, trade_id, state, delivery_date) \
         VALUES ($1, $2, 'RELEASED', date '2026-12-05')",
    )
    .bind(bar)
    .bind(trade)
    .execute(pool)
    .await
    .unwrap();
}

/// An OPEN `carry_settle` ask on `trade` (0210): the FR-56 awaiting-decision flag.
pub async fn seed_carry_settle(pool: &PgPool, trade: i64) {
    sqlx::query(
        "INSERT INTO ask (q_no, kind, chat_jid, payload, state) \
         VALUES ($1, 'carry_settle', $2, jsonb_build_object('trade_id', $3::bigint), 'OPEN')",
    )
    .bind("Q-1")
    .bind("120363000000000001@g.us")
    .bind(trade)
    .execute(pool)
    .await
    .unwrap();
}

/// The seeded parties and commodities.
#[derive(Clone, Copy, Debug)]
pub struct Seeded {
    pub a: i64,
    pub b: i64,
    pub silver: i64,
    pub gold: i64,
}

/// Open buy and sell trades across two parties and two commodities: party A buys silver for
/// 2026-12-10 (40000 of 100000 delivered) and 2026-12-12 (INCOMPLETE), sells gold with no
/// promised date and an OPEN carry_settle ask; party B buys gold for 2026-12-11 and has a void
/// silver buy that the report must not count.
pub async fn seed_report(pool: &PgPool) -> Seeded {
    let a = seed_party(pool, "A").await;
    let b = seed_party(pool, "B").await;
    let silver = commodity(pool, "silver").await;
    let gold = commodity(pool, "gold").await;
    let t1 = seed_trade(
        pool,
        NewTrade {
            party: a,
            side: "buy",
            trade_type: "regular",
            commodity: silver,
            qty: 100_000,
            promised: Some("2026-12-10"),
            serial: 1,
            reference: "T-1",
            void: false,
        },
    )
    .await;
    seed_delivery(pool, t1, silver, 40_000).await;
    seed_trade(
        pool,
        NewTrade {
            party: a,
            side: "buy",
            trade_type: "INCOMPLETE",
            commodity: silver,
            qty: 50_000,
            promised: Some("2026-12-12"),
            serial: 2,
            reference: "T-2",
            void: false,
        },
    )
    .await;
    let t3 = seed_trade(
        pool,
        NewTrade {
            party: a,
            side: "sell",
            trade_type: "regular",
            commodity: gold,
            qty: 30_000,
            promised: None,
            serial: 1,
            reference: "T-3",
            void: false,
        },
    )
    .await;
    seed_carry_settle(pool, t3).await;
    seed_trade(
        pool,
        NewTrade {
            party: b,
            side: "buy",
            trade_type: "regular",
            commodity: gold,
            qty: 20_000,
            promised: Some("2026-12-11"),
            serial: 1,
            reference: "T-4",
            void: false,
        },
    )
    .await;
    seed_trade(
        pool,
        NewTrade {
            party: b,
            side: "buy",
            trade_type: "regular",
            commodity: silver,
            qty: 70_000,
            promised: Some("2026-12-10"),
            serial: 3,
            reference: "T-5",
            void: true,
        },
    )
    .await;
    Seeded { a, b, silver, gold }
}

/// `[booked, delivered, pending, incomplete_qty]`.
pub type Sums = [i64; 4];

/// One expected row; `g` is `(g_party, g_date, g_commodity)`.
pub fn row(
    g: (bool, bool, bool),
    party_id: Option<i64>,
    side: &str,
    commodity_id: Option<i64>,
    promised_date: Option<&str>,
    sums: Sums,
    short_awaiting_decision: bool,
) -> GroupRow {
    GroupRow {
        g_party: g.0,
        g_date: g.1,
        g_commodity: g.2,
        party_id,
        side: side.to_owned(),
        commodity_id,
        promised_date: promised_date.map(str::to_owned),
        booked: sums[0],
        delivered: sums[1],
        pending: sums[2],
        incomplete_qty: sums[3],
        short_awaiting_decision,
    }
}

/// `ReportAudit` that records every `(entry, code_num)`.
#[derive(Clone, Default)]
pub struct Audits(pub Arc<Mutex<Vec<(Entry, u16)>>>);

impl ReportAudit for Audits {
    async fn report_failed(&self, entry: Entry, code_num: u16) {
        self.0.lock().unwrap().push((entry, code_num));
    }
}
