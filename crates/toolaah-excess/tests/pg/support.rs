//! Test database, a test-only `Tx` over sqlx that mirrors `toolaah-db`'s `PgTx`, and row seeds for
//! the U2.00e suite. Production uses `PgDb`/`PgTx`; this exists only to drive `PgExcessStore`.
// Fns here return `Result<_, Error>`; the Error shape is fixed (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::str::FromStr;

use async_trait::async_trait;
use sqlx::postgres::{PgArguments, PgConnectOptions, PgPoolOptions};
use sqlx::query::Query;
use sqlx::{
    AssertSqlSafe, Connection, PgConnection, PgPool, Postgres, Row, SqlSafeStr, Transaction,
};
use toolaah_ports::{Error, ErrorCode, Param, Tx};
use toolaah_types::{AllocationId, CommodityId, LegalEntityId};

/// A fresh schema with `contracts/sql` 0001, 0002 and 0003 applied, and a pool on it.
pub struct TestDb {
    pub pool: PgPool,
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema named per test and process, then the
/// migrations; `None` (after the `SKIP pg` line) when the variable is unset.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("u2_00e_{name}_{}", std::process::id());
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
    for f in [
        "0001_unit_commodity.sql",
        "0002_party.sql",
        "0003_trade_stock_alloc.sql",
    ] {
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
    Some(TestDb { pool })
}

/// The FK targets one `excess_entry` row needs.
#[derive(Clone, Copy, Debug)]
pub struct Seed {
    pub legal_entity_id: LegalEntityId,
    pub commodity_id: CommodityId,
    pub alloc_id: AllocationId,
}

impl TestDb {
    pub async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.pool).await.unwrap()
    }

    /// Legal entity, party, buy trade, receipt, bar and allocation on silver.
    pub async fn seed(&self) -> Seed {
        let commodity: i64 = sqlx::query_scalar("select id from commodity where code = 'silver'")
            .fetch_one(&self.pool)
            .await
            .unwrap();
        let le: i64 = sqlx::query_scalar(
            "insert into legal_entity (name, gstin) values ('LE-A', '27AAAAA0000A1Z5') returning id",
        )
        .fetch_one(&self.pool)
        .await
        .unwrap();
        let party: i64 = sqlx::query_scalar(
            "insert into party (code, display_name, legal_entity_id) values ('P-A', 'P-A', $1) \
             returning id",
        )
        .bind(le)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        let trade: i64 = sqlx::query_scalar(
            "insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
             tax_profile, price_state, serial, ref, source, trade_day) values ('buy', 'regular', \
             'FIXED_MCX', $1, $2, 300000, '{}'::jsonb, 'OPEN_UNPRICED', 1, 'T-1', 'ui', \
             date '2026-12-05') returning id",
        )
        .bind(party)
        .bind(commodity)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        let receipt: i64 = sqlx::query_scalar(
            "insert into receipt (trade_id, received_at) values ($1, now()) returning id",
        )
        .bind(trade)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        let bar: i64 = sqlx::query_scalar(
            "insert into bar (commodity_id, lot, seq, weight, receipt_id) \
             values ($1, 'L1', 1, 300000, $2) returning id",
        )
        .bind(commodity)
        .bind(receipt)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        let alloc: i64 = sqlx::query_scalar(
            "insert into allocation (bar_id, trade_id, state, delivery_date) \
             values ($1, $2, 'COMMITTED', date '2026-12-05') returning id",
        )
        .bind(bar)
        .bind(trade)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        Seed {
            legal_entity_id: LegalEntityId::new(le),
            commodity_id: CommodityId::new(commodity),
            alloc_id: AllocationId::new(alloc),
        }
    }

    /// One `excess_entry` row written outside the store; returns its id.
    pub async fn entry(&self, s: Seed, qty_delta: i64, reverses_id: Option<i64>) -> i64 {
        sqlx::query_scalar(
            "insert into excess_entry (legal_entity_id, commodity_id, qty_delta, alloc_id, \
             reverses_id) values ($1, $2, $3, $4, $5) returning id",
        )
        .bind(s.legal_entity_id.get())
        .bind(s.commodity_id.get())
        .bind(qty_delta)
        .bind(s.alloc_id.get())
        .bind(reverses_id)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// `(legal_entity_id, commodity_id, qty_delta, alloc_id, reverses_id)` of one row.
    pub async fn row(&self, id: i64) -> (i64, i64, i64, i64, Option<i64>) {
        let r = sqlx::query(
            "select legal_entity_id, commodity_id, qty_delta, alloc_id, reverses_id \
             from excess_entry where id = $1",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4))
    }

    /// Rows with `reverses_id = id`.
    pub async fn reversals(&self, id: i64) -> i64 {
        sqlx::query_scalar("select count(*) from excess_entry where reverses_id = $1")
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    /// A READ COMMITTED txn with a local `lock_timeout`, as `PgTx::begin` opens it.
    pub async fn tx(&self, lock_timeout: &str) -> Box<dyn Tx> {
        let conn = self.pool.acquire().await.unwrap();
        let mut tx = Transaction::begin(
            conn,
            Some("BEGIN ISOLATION LEVEL READ COMMITTED".into_sql_str()),
        )
        .await
        .unwrap();
        sqlx::query("SELECT set_config('lock_timeout', $1, true)")
            .bind(lock_timeout)
            .execute(&mut *tx)
            .await
            .unwrap();
        Box::new(TestPgTx(tx))
    }
}

/// Returns once some session waits on a row lock taken by `PgExcessStore::get`.
pub async fn wait_for_lock_waiter(pool: &PgPool) {
    loop {
        let waiting: i64 = sqlx::query_scalar(
            "select count(*) from pg_stat_activity where wait_event_type = 'Lock' \
             and query = 'SELECT id FROM excess_entry WHERE id = $1 FOR UPDATE'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        if waiting > 0 {
            return;
        }
        tokio::task::yield_now().await;
    }
}

/// Test-only `Tx` over a sqlx transaction; dropping it without `commit` rolls back.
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

/// The SQLSTATE mapping of `toolaah-db/src/db/error.rs`.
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

#[async_trait]
impl Tx for TestPgTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.0.commit().await.map_err(map)
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        bind(sqlx::query(sql), params)
            .execute(&mut *self.0)
            .await
            .map(|r| r.rows_affected())
            .map_err(map)
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        let row = bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.0)
            .await
            .map_err(map)?;
        row.map(|r| r.try_get::<i64, _>(0).map_err(map)).transpose()
    }
}
