//! Test database, fixed clock, test `Ledger` and seed rows for the M09 Postgres tests.
//! Copies the `test_db` pattern of `crates/toolaah-core-bin/tests/common/mod.rs`.
#![allow(dead_code)]

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use toolaah_ports::{
    Clock, Error, ErrorCode, Idem, IstDate, Ledger, MockIdem, Mono, NewEvent, PricingType, Side,
    Source, TradeCreate, Tx, UnitQty, UtcTime, WriteCtx,
};
use toolaah_trade::pg::PgTrade;
use toolaah_types::{CommodityId, EventSeq, Money, PartyId, Qty};

/// 2027-01-15 03:00 UTC (08:30 IST), the fixed test instant.
pub const START: i64 = 1_800_000_000_000_000;
/// Trade day of [`START`].
pub const DAY: &str = "2027-01-15";
/// `contracts/sql` files every test schema runs.
const FILES: &[&str] = &[
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0003_trade_stock_alloc.sql",
    "0004_docs_vaults_templates.sql",
    "0005_ask.sql",
    "0010_event_ledger.sql",
    "0012_outbox.sql",
    "0200_note.sql",
    "0209_trade_delivery_closed_short.sql",
];
/// Seeded commodity ids (0001): silver in kg with a 30 kg peti, gold in g without one.
pub const SILVER: CommodityId = CommodityId::new(1);
pub const GOLD: CommodityId = CommodityId::new(2);
/// Silver peti at 1e-4 kg.
pub const PETI: i64 = 300_000;
/// Seeded party with `tds_rate_bp` 25.
pub const PARTY: PartyId = PartyId::new(1);
pub const TDS_BP: i32 = 25;

/// One test schema; `drop` removes it.
pub struct TestDb {
    pub pool: PgPool,
    base: PgConnectOptions,
    schema: String,
}

/// A fresh schema with [`FILES`] and the seed party, or `None` (with a `SKIP` line) when
/// `TOOLAAH_TEST_DB_URL` is unset.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip(&format!("SKIP {name}: TOOLAAH_TEST_DB_URL is not set"));
        return None;
    };
    let schema = format!("u2_00b_{name}_{}", std::process::id());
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
    for f in FILES {
        let sql = std::fs::read_to_string(dir.join(f)).unwrap();
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
    sqlx::raw_sql(
        "INSERT INTO legal_entity (name, gstin) VALUES ('Co', '27AAAAA0000A1Z5');
         INSERT INTO party (code, display_name, legal_entity_id, tds_rate_bp) VALUES ('p1', 'P1', 1, 25);",
    )
    .execute(&mut c)
    .await
    .unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(opts)
        .await
        .unwrap();
    Some(TestDb { pool, base, schema })
}

impl TestDb {
    /// Closes the pool and drops the schema.
    pub async fn drop(self) {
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

    /// `TOOLAAH_TEST_DB_URL` with the search path on this schema, for a `PgDb` (CR-122).
    pub fn scoped_url(&self) -> String {
        let url = std::env::var("TOOLAAH_TEST_DB_URL").unwrap();
        let sep = if url.contains('?') { '&' } else { '?' };
        format!("{url}{sep}options=-c%20search_path%3D{}", self.schema)
    }

    pub async fn last_seq(&self) -> i64 {
        sqlx::query_scalar("SELECT last_seq FROM ledger_head WHERE id = 1")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    pub async fn trade_count(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM trade")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    /// `(trade_id, version)` of every `reallot` outbox row, in id order (CR-185).
    pub async fn reallot_rows(&self) -> Vec<(i64, i64)> {
        sqlx::query_as(
            "SELECT (payload->>'trade_id')::bigint, (payload->>'version')::bigint FROM outbox
             WHERE kind = 'reallot' ORDER BY id",
        )
        .fetch_all(&self.pool)
        .await
        .unwrap()
    }

    /// `(qty, qty_packages, version)` of a trade.
    pub async fn qty_version(&self, id: i64) -> (i64, Option<i64>, i32) {
        sqlx::query_as("SELECT qty, qty_packages, version FROM trade WHERE id = $1")
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    /// The whole row as JSON text, to show a refused write changed nothing.
    pub async fn row_json(&self, id: i64) -> String {
        sqlx::query_scalar("SELECT to_jsonb(t)::text FROM trade t WHERE id = $1")
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    /// Inserts a trade by SQL (not through the stores) and returns its id.
    pub async fn seed_trade(&self, s: Seed) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty,
                 qty_packages, premium_paise, tax_profile, price_state, serial, ref, source, trade_day)
             VALUES ($1, 'NORMAL', $2, 1, $3, $4, $5, 1500, '{\"tds_rate_bp\": 25}', $6,
                 (SELECT coalesce(max(serial), 0) + 1 FROM trade WHERE commodity_id = $3 AND side = $1),
                 'S-' || (SELECT count(*) + 1 FROM trade), 'ui', DATE '2027-01-14')
             RETURNING id",
        )
        .bind(s.side)
        .bind(s.pricing)
        .bind(s.commodity)
        .bind(s.qty)
        .bind(s.qty_packages)
        .bind(s.price_state)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// A receipt, bar and allocation in `state` for `trade_id`, the bar weighing `weight`.
    pub async fn seed_allocation(&self, trade_id: i64, state: &str, seq: i32, weight: i64) -> i64 {
        let receipt: i64 = sqlx::query_scalar(
            "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
        )
        .bind(trade_id)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        let bar: i64 = sqlx::query_scalar(
            "INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id) VALUES (1, 'L1', $1, $2, $3)
             RETURNING id",
        )
        .bind(seq)
        .bind(weight)
        .bind(receipt)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        sqlx::query_scalar(
            "INSERT INTO allocation (bar_id, trade_id, state, delivery_date)
             VALUES ($1, $2, $3, DATE '2027-01-16') RETURNING id",
        )
        .bind(bar)
        .bind(trade_id)
        .bind(state)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }
}

/// A trade row to seed.
pub struct Seed {
    pub side: &'static str,
    pub pricing: &'static str,
    pub commodity: i64,
    pub qty: i64,
    pub qty_packages: Option<i64>,
    pub price_state: &'static str,
}

impl Seed {
    /// Unpriced silver buy of 2 peti, `UNFIXED_MCX_LATER`.
    pub fn unfixed() -> Seed {
        Seed {
            side: "buy",
            pricing: "UNFIXED_MCX_LATER",
            commodity: 1,
            qty: 2 * PETI,
            qty_packages: Some(2),
            price_state: "OPEN_UNPRICED",
        }
    }
}

/// Fixed test clock at [`START`].
pub struct FixedClock;

impl Clock for FixedClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(START)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(
        &self,
        _deadline: Mono,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

/// Test-only `Ledger`: bumps `ledger_head.last_seq` through the given `Tx` and records the event.
/// With `fail` it bumps, then returns an error, so the caller must roll the bump back too.
#[derive(Default)]
pub struct TestLedger {
    pub fail: bool,
    pub events: Mutex<Vec<NewEvent>>,
}

#[async_trait]
impl Ledger for TestLedger {
    async fn append(&self, tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        let seq = tx
            .fetch_i64(
                "UPDATE ledger_head SET last_seq = last_seq + 1 WHERE id = 1 RETURNING last_seq",
                &[],
            )
            .await?
            .ok_or_else(|| Error::new(ErrorCode::Internal, "no ledger_head row"))?;
        self.events.lock().unwrap().push(event);
        if self.fail {
            return Err(Error::new(ErrorCode::Internal, "test ledger failure"));
        }
        Ok(EventSeq::new(seq))
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        _event: NewEvent,
    ) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "not used"))
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "not used"))
    }
}

/// The dup key the mock returns: the qty in the first 8 bytes, so different quantities differ.
pub fn dup_key_for(qty: Qty) -> [u8; 32] {
    let mut k = [0u8; 32];
    k[..8].copy_from_slice(&qty.e4().to_be_bytes());
    k
}

pub fn idem() -> Arc<dyn Idem> {
    let mut m = MockIdem::new();
    m.expect_dup_key()
        .returning(|_, _, qty, _, _| dup_key_for(qty));
    Arc::new(m)
}

/// The handle over `db` with `ledger`.
pub fn handle(db: &TestDb, ledger: Arc<TestLedger>) -> PgTrade {
    PgTrade::new(db.pool.clone(), ledger, idem(), Arc::new(FixedClock))
}

pub fn ctx(source: Source) -> WriteCtx {
    let mut c = WriteCtx::new(source, "919800000001");
    c.msg_id = Some("wamid.1".into());
    c
}

/// A silver buy of `peti` peti with a premium, `UNFIXED_MCX_LATER`, trade type `NORMAL`.
pub fn body(peti: i64) -> TradeCreate {
    let mut b = TradeCreate::new(
        Side::Buy,
        PricingType::UnfixedMcxLater,
        "NORMAL",
        PARTY,
        SILVER,
        UnitQty::new(Qty::from_e4(peti * PETI), "kg"),
    );
    b.premium_paise = Some(Money::from_paise(1_500));
    b
}
