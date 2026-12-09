//! Test database, test-only `Tx`/`Db` over sqlx, a fixed clock and row seeds for the U2.00c suite.
//! Production uses `toolaah-db`'s `PgDb`/`PgTx`; these exist only to drive the stores in tests.
// Closures here yield `Result<_, Error>`; the Error shape is fixed (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use sqlx::postgres::{PgArguments, PgConnectOptions, PgPoolOptions};
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool, Postgres, Row, Transaction};
use toolaah_ports::{
    Clock, Db, Error, ErrorCode, IstDate, Ledger, MockLedger, Mono, NewEvent, Param, Source, Tx,
    UtcTime, WriteCtx,
};
use toolaah_types::EventSeq;

/// Fixed `Clock::now_utc` for every test.
pub const NOW: i64 = 1_764_288_000_000_000;

/// A fresh schema with `contracts/sql` 0001, 0002, 0003 and 0007 applied, and a pool on it.
pub struct TestDb {
    pub pool: PgPool,
    pub opts: PgConnectOptions,
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema named per test and process, then the
/// migrations; `None` (after a `SKIP` line) when the variable is unset.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let opts = empty_schema(name).await?;
    migrate(&opts).await;
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(opts.clone())
        .await
        .unwrap();
    Some(TestDb { pool, opts })
}

/// A new, empty schema named per test and process; options whose `search_path` is that schema.
/// `None` (after a `SKIP` line) when `TOOLAAH_TEST_DB_URL` is unset.
pub async fn empty_schema(name: &str) -> Option<PgConnectOptions> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip(&format!("SKIP pg::{name}: TOOLAAH_TEST_DB_URL unset"));
        return None;
    };
    let schema = format!("u2_00c_{name}_{}", std::process::id());
    let base = PgConnectOptions::from_str(&url).unwrap();
    let mut c = PgConnection::connect_with(&base).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    Some(base.options([("search_path", schema.as_str())]))
}

/// Applies `contracts/sql` 0001, 0002, 0003 and 0007 to the schema of `opts`.
pub async fn migrate(opts: &PgConnectOptions) {
    let mut c = PgConnection::connect_with(opts).await.unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    for f in [
        "0001_unit_commodity.sql",
        "0002_party.sql",
        "0003_trade_stock_alloc.sql",
        "0007_bar_brand.sql",
    ] {
        let sql = std::fs::read_to_string(dir.join(f)).unwrap();
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
}

/// The test-only `Db` over `pool`.
pub fn db_on(pool: PgPool) -> Arc<dyn Db> {
    Arc::new(TestPgDb(pool))
}

impl TestDb {
    /// A connection outside the pool, for a second session.
    pub async fn connect(&self) -> PgConnection {
        PgConnection::connect_with(&self.opts).await.unwrap()
    }

    pub async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.pool).await.unwrap()
    }

    pub async fn commodity_id(&self, code: &str) -> i64 {
        sqlx::query_scalar("select id from commodity where code = $1")
            .bind(code)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    /// A legal entity and party; returns the party id.
    pub async fn party(&self, code: &str) -> i64 {
        let le: i64 = sqlx::query_scalar(
            "insert into legal_entity (name, gstin) values ($1, '27AAAAA0000A1Z5') returning id",
        )
        .bind(code)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        sqlx::query_scalar(
            "insert into party (code, display_name, legal_entity_id) values ($1, $1, $2) returning id",
        )
        .bind(code)
        .bind(le)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// A `side` (`buy` or `sell`) trade with `party`; returns the trade id.
    pub async fn trade(&self, party: i64, commodity_id: i64, side: &str) -> i64 {
        sqlx::query_scalar(
            "insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
             tax_profile, price_state, serial, ref, source, trade_day) \
             select $3, 'regular', 'FIXED_MCX', $1, $2, 300000, '{}'::jsonb, 'OPEN_UNPRICED', \
             n, 'T-' || n::text, 'ui', date '2026-12-04' \
             from (select coalesce(max(serial), 0) + 1 as n from trade) s returning id",
        )
        .bind(party)
        .bind(commodity_id)
        .bind(side)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// A buy trade from `party` and a receipt on it; returns the receipt id.
    pub async fn receipt(&self, party: i64, commodity_id: i64) -> i64 {
        let trade = self.trade(party, commodity_id, "buy").await;
        sqlx::query_scalar(
            "insert into receipt (trade_id, received_at) values ($1, now()) returning id",
        )
        .bind(trade)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// One bar row; returns its id.
    pub async fn bar(&self, b: NewBarRow<'_>) -> i64 {
        sqlx::query_scalar(
            "insert into bar (commodity_id, lot, seq, bar_no, weight, receipt_id, distinct_of, \
             brand, supplier_party_id) values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning id",
        )
        .bind(b.commodity_id)
        .bind(b.lot)
        .bind(b.seq)
        .bind(b.bar_no)
        .bind(b.weight)
        .bind(b.receipt_id)
        .bind(b.distinct_of)
        .bind(b.brand)
        .bind(b.supplier)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// `bar_no, weight, distinct_of, version, updated_at` (as unix micros) of one bar.
    pub async fn bar_state(&self, id: i64) -> BarState {
        let row = sqlx::query(
            "select bar_no, weight, distinct_of, version, \
             (extract(epoch from updated_at) * 1000000)::bigint as at from bar where id = $1",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        BarState {
            bar_no: row.get("bar_no"),
            weight: row.get("weight"),
            distinct_of: row.get("distinct_of"),
            version: row.get("version"),
            updated_at: row.get("at"),
        }
    }

    pub async fn allocate(&self, bar: i64, receipt: i64, state: &str) {
        sqlx::query(
            "insert into allocation (bar_id, trade_id, state, delivery_date) \
             select $1, trade_id, $3, date '2026-12-05' from receipt where id = $2",
        )
        .bind(bar)
        .bind(receipt)
        .bind(state)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    pub fn db(&self) -> Arc<dyn Db> {
        db_on(self.pool.clone())
    }

    /// Every `bar` row of `receipt_id` in seq order.
    pub async fn receipt_bars(&self, receipt_id: i64) -> Vec<BarRow> {
        sqlx::query(
            "select lot, seq, bar_no, weight, commodity_id, brand, supplier_party_id from bar \
             where receipt_id = $1 order by seq",
        )
        .bind(receipt_id)
        .fetch_all(&self.pool)
        .await
        .unwrap()
        .iter()
        .map(|r| BarRow {
            lot: r.get("lot"),
            seq: r.get("seq"),
            bar_no: r.get("bar_no"),
            weight: r.get("weight"),
            commodity_id: r.get("commodity_id"),
            brand: r.get("brand"),
            supplier: r.get("supplier_party_id"),
        })
        .collect()
    }

    pub async fn tx(&self) -> Box<dyn Tx> {
        TestPgDb(self.pool.clone()).tx().await.unwrap()
    }
}

/// Inputs for [`TestDb::bar`].
pub struct NewBarRow<'a> {
    pub commodity_id: i64,
    pub lot: &'a str,
    pub seq: i32,
    pub bar_no: Option<&'a str>,
    pub weight: i64,
    pub receipt_id: i64,
    pub distinct_of: Option<i64>,
    pub brand: &'a str,
    pub supplier: i64,
}

/// The receipt-written columns of one `bar` row.
#[derive(Debug, PartialEq, Eq)]
pub struct BarRow {
    pub lot: String,
    pub seq: i32,
    pub bar_no: Option<String>,
    pub weight: i64,
    pub commodity_id: i64,
    pub brand: String,
    pub supplier: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct BarState {
    pub bar_no: Option<String>,
    pub weight: i64,
    pub distinct_of: Option<i64>,
    pub version: i32,
    pub updated_at: i64,
}

/// Test-only `Tx` over a sqlx transaction; drop without `commit` rolls back.
pub struct TestPgTx(Transaction<'static, Postgres>);

fn bind<'q>(
    mut q: Query<'q, Postgres, PgArguments>,
    params: &[Param],
) -> Query<'q, Postgres, PgArguments> {
    for p in params {
        q = match *p {
            Param::I64(v) => q.bind(v),
            Param::Text(ref v) => q.bind(v.as_ref()),
            Param::Bool(v) => q.bind(v),
        };
    }
    q
}

fn internal(e: sqlx::Error) -> Error {
    Error::new(ErrorCode::Internal, format!("test db: {e}"))
}

#[async_trait]
impl Tx for TestPgTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.0.commit().await.map_err(internal)
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        bind(sqlx::query(sql), params)
            .execute(&mut *self.0)
            .await
            .map(|r| r.rows_affected())
            .map_err(internal)
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        let row = bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.0)
            .await
            .map_err(internal)?;
        row.map(|r| r.try_get::<i64, _>(0).map_err(internal))
            .transpose()
    }
}

/// Test-only `Db`: each `tx()` is a READ COMMITTED transaction on the pool.
pub struct TestPgDb(PgPool);

#[async_trait]
impl Db for TestPgDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        let tx = self.0.begin().await.map_err(internal)?;
        Ok(Box::new(TestPgTx(tx)))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

pub struct FixedClock;

impl Clock for FixedClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(NOW)
    }
    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }
    fn monotonic(&self) -> Mono {
        Mono::from_duration(std::time::Duration::ZERO)
    }
    // `toolaah_clock::Sleep`; toolaah-clock is not a direct dependency of this crate.
    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(std::future::ready(()))
    }
}

/// A `MockLedger` that records every appended event, or one that must never be called.
pub fn ledger(appends: bool) -> (Arc<dyn Ledger>, Arc<Mutex<Vec<NewEvent>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut ledger = MockLedger::new();
    if appends {
        let log = Arc::clone(&seen);
        ledger.expect_append().returning(move |_, ev| {
            log.lock().unwrap().push(ev);
            Ok(EventSeq::new(1))
        });
    } else {
        ledger.expect_append().never();
    }
    (Arc::new(ledger), seen)
}

pub fn ctx() -> WriteCtx {
    let mut ctx = WriteCtx::new(Source::Ui, "ui");
    ctx.msg_id = Some("wamid.u2-00c".to_string());
    ctx
}
