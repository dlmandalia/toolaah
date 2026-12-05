//! Test-only harness: a fresh schema per test, a `Tx`/`Db` over sqlx, a recording `Ledger`, a fixed
//! `Clock` and row seeding. The `test_db` shape follows `crates/toolaah-core-bin/tests/common`.

use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sqlx::postgres::{PgArguments, PgConnectOptions, PgPoolOptions};
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool, Postgres, Row, Transaction};
use toolaah_delivery::pg::PgHandoverStore;
use toolaah_ports::{
    Clock, Db, Error, ErrorCode, IstDate, Ledger, Mono, NewEvent, Param, Source, Tx, UtcTime,
    WriteCtx,
};
use toolaah_types::{AllocationId, EventSeq};

/// 2027-01-15 03:00 UTC, an arbitrary fixed instant.
pub const NOW: i64 = 1_800_000_000_000_000;
/// The date allocations are seeded with (the DO date).
pub const DO_DATE: &str = "2027-01-10";
/// The physical handover date the tests release with.
pub const HANDOVER: IstDate = IstDate {
    year: 2027,
    month: 1,
    day: 15,
};
/// How long a blocked `lock` must stay blocked.
pub const BLOCKED: Duration = Duration::from_millis(300);
/// Upper bound for a released waiter to finish.
pub const FINISH: Duration = Duration::from_secs(10);

/// The files that give `trade`, `bar`, `allocation`, `ask` (for the 0209 view) and the 0209 trigger.
const SQL: &[&str] = &[
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0003_trade_stock_alloc.sql",
    "0005_ask.sql",
    "0209_trade_delivery_closed_short.sql",
];

/// A fresh schema on the test database with [`SQL`] applied, and a pool on it.
pub struct TestDb {
    pub pool: PgPool,
    schema: String,
    base: PgConnectOptions,
}

impl TestDb {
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

    /// The `Db` port over this schema.
    pub fn db(&self) -> Arc<dyn Db> {
        Arc::new(TestPgDb {
            pool: self.pool.clone(),
        })
    }

    /// A `Tx` on this schema, as `Db::tx` gives it.
    pub async fn tx(&self) -> Box<dyn Tx> {
        self.db().tx().await.unwrap()
    }
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema, then [`SQL`]; `None` when it is unset.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        println!("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("u2_00i_{name}_{}", std::process::id());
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
    // The shared test database can take minutes to hand out a connection under factory load.
    let pool = PgPoolOptions::new()
        .max_connections(6)
        .acquire_timeout(Duration::from_secs(600))
        .connect_with(opts)
        .await
        .unwrap();
    Some(TestDb { pool, schema, base })
}

/// `Db` that hands out [`TestPgTx`] from the pool.
struct TestPgDb {
    pool: PgPool,
}

#[async_trait]
impl Db for TestPgDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        let tx = self.pool.begin().await.map_err(map)?;
        Ok(Box::new(TestPgTx { tx }))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// `Tx` over a sqlx transaction; binds `Param` and maps SQLSTATE the way `toolaah-db`'s `PgTx` does.
/// Dropping it without `commit` rolls back.
struct TestPgTx {
    tx: Transaction<'static, Postgres>,
}

#[async_trait]
impl Tx for TestPgTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.tx.commit().await.map_err(map)
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        bind(sqlx::query(sql), params)
            .execute(&mut *self.tx)
            .await
            .map(|done| done.rows_affected())
            .map_err(map)
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        let row = bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(map)?;
        match row {
            Some(row) => row.try_get::<i64, _>(0).map(Some).map_err(map),
            None => Ok(None),
        }
    }
}

fn bind<'q>(
    mut q: Query<'q, Postgres, PgArguments>,
    params: &[Param],
) -> Query<'q, Postgres, PgArguments> {
    for p in params {
        q = match *p {
            Param::I64(v) => q.bind(v),
            Param::Text(ref v) => q.bind(v.as_ref().to_owned()),
            Param::Bool(v) => q.bind(v),
        };
    }
    q
}

/// Same SQLSTATE mapping as `toolaah-db` `db/error.rs`.
fn map(e: sqlx::Error) -> Error {
    let code = match &e {
        sqlx::Error::PoolTimedOut => ErrorCode::Busy,
        sqlx::Error::Database(db) => match db.code().as_deref() {
            Some("40P01" | "40001") => ErrorCode::RetryExhausted,
            Some("55P03") => ErrorCode::Busy,
            _ => ErrorCode::Internal,
        },
        _ => ErrorCode::Internal,
    };
    Error::new(code, format!("db: {e}"))
}

/// `Ledger` that counts `append` calls and keeps the last event.
#[derive(Default)]
pub struct RecordingLedger {
    events: Mutex<Vec<NewEvent>>,
}

impl RecordingLedger {
    pub fn calls(&self) -> usize {
        self.events.lock().unwrap().len()
    }

    pub fn last(&self) -> Option<NewEvent> {
        self.events.lock().unwrap().last().cloned()
    }
}

#[async_trait]
impl Ledger for RecordingLedger {
    async fn append(&self, _tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        let mut events = self.events.lock().unwrap();
        events.push(event);
        Ok(EventSeq::new(events.len() as i64))
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        _event: NewEvent,
    ) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "not used by handover"))
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "not used by handover"))
    }
}

/// `Clock` stopped at [`NOW`].
pub struct FixedClock;

impl Clock for FixedClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(NOW)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

/// A store over a fresh recording ledger and the fixed clock.
pub fn store() -> (PgHandoverStore, Arc<RecordingLedger>) {
    let ledger = Arc::new(RecordingLedger::default());
    (
        PgHandoverStore::new(ledger.clone(), Arc::new(FixedClock)),
        ledger,
    )
}

pub fn ctx() -> WriteCtx {
    let mut ctx = WriteCtx::new(Source::Wa, "919800000001");
    ctx.msg_id = Some("wamid.u2-00i".to_owned());
    ctx
}

pub fn aid(id: i64) -> AllocationId {
    AllocationId::new(id)
}

/// Inserts a legal entity, party and commodity once; returns `(party_id, commodity_id)`.
pub async fn masters(pool: &PgPool) -> (i64, i64) {
    let le: i64 = sqlx::query_scalar(
        "INSERT INTO legal_entity (name, gstin) VALUES ('LKS', '24AAAAA0000A1Z5') RETURNING id",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let party: i64 = sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) VALUES ('P1', 'Party 1', $1) RETURNING id",
    )
    .bind(le)
    .fetch_one(pool)
    .await
    .unwrap();
    let commodity: i64 = sqlx::query_scalar(
        "INSERT INTO commodity (code, name, base_unit, weight_tolerance) VALUES ('AU', 'Gold', 'g', 0) RETURNING id",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    (party, commodity)
}

/// Inserts a sell trade numbered `serial`; returns its id.
pub async fn trade(pool: &PgPool, masters: (i64, i64), serial: i32) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         tax_profile, price_state, serial, ref, source, trade_day) \
         VALUES ('sell', 'gold', 'OUTRIGHT', $1, $2, 10000000, '{}'::jsonb, 'OPEN_PRICED', $3, \
         'S-' || $3::text, 'ui', DATE '2027-01-05') RETURNING id",
    )
    .bind(masters.0)
    .bind(masters.1)
    .bind(serial)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Inserts a receipt, a bar and one allocation of `trade` in `state` on [`DO_DATE`]; returns its id.
pub async fn alloc(pool: &PgPool, masters: (i64, i64), trade: i64, state: &str) -> i64 {
    let receipt: i64 = sqlx::query_scalar(
        "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
    )
    .bind(trade)
    .fetch_one(pool)
    .await
    .unwrap();
    let bar: i64 = sqlx::query_scalar(
        "INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id) \
         VALUES ($1, gen_random_uuid()::text, 1, 1000000, $2) RETURNING id",
    )
    .bind(masters.1)
    .bind(receipt)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query_scalar(
        "INSERT INTO allocation (bar_id, trade_id, state, delivery_date) \
         VALUES ($1, $2, $3, $4::date) RETURNING id",
    )
    .bind(bar)
    .bind(trade)
    .bind(state)
    .bind(DO_DATE)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// `(state, delivery_date as YYYY-MM-DD, version)` of an allocation.
pub async fn row(pool: &PgPool, id: i64) -> (String, String, i32) {
    sqlx::query_as(
        "SELECT state, to_char(delivery_date, 'YYYY-MM-DD'), version FROM allocation WHERE id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}
