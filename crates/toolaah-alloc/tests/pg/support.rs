//! Test DB, seed rows, a sqlx-backed `Db`/`Tx`, a fixed clock and a greedy solver for the `pg`
//! tests. Each test gets its own schema loaded from `contracts/sql` and drops it at the end.

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use sqlx::postgres::{PgArguments, PgConnectOptions, PgPoolOptions};
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool, Postgres, Row, Transaction};
use toolaah_alloc::bar_cap::{CapHit, CapLog};
use toolaah_ports::{
    AllocEngine, Clock, Db, Error, ErrorCode, IstDate, Mono, Param, Plan, PlanLine, SolveErr,
    SolveInput, Tx, UtcTime,
};
use toolaah_types::Qty;

/// The `contracts/sql` files the stores read, in apply order.
const SQL_FILES: &[&str] = &[
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0003_trade_stock_alloc.sql",
    "0005_ask.sql",
    "0012_outbox.sql",
    "0209_trade_delivery_closed_short.sql",
    "0211_allocation_package_qty.sql",
    "0214_delivery_net.sql",
    "0216_trade_delivery_v_net.sql",
    "0227_due_scan_perf.sql",
];

/// 0014's role step for the two roles 0214 and 0227 grant to; a role that exists is left as it is.
const ROLES: &str = "do $$ begin \
     if not exists (select from pg_roles where rolname = 'toolaah_app') then \
     create role toolaah_app login; end if; \
     if not exists (select from pg_roles where rolname = 'toolaah_ro') then \
     create role toolaah_ro login; end if; end $$";

/// Serialises [`ROLES`] with the other test harnesses that apply 0014: roles are cluster-wide,
/// so two first runs on a fresh cluster could both try to create the same role.
const ROLE_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const ROLE_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";

/// The run date and `Clock::today_ist` of every test.
pub const TODAY: IstDate = IstDate {
    year: 2026,
    month: 12,
    day: 5,
};
pub const TODAY_TEXT: &str = "2026-12-05";

/// One test's schema and a pool whose connections use it.
pub struct TestDb {
    pub pool: PgPool,
    base: PgConnectOptions,
    schema: String,
}

/// A fresh schema `u2_00d_<name>_<pid>` with `SQL_FILES` applied, or `None` (and a `SKIP` line)
/// when `TOOLAAH_TEST_DB_URL` is unset.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let url = match std::env::var("TOOLAAH_TEST_DB_URL") {
        Ok(u) if !u.is_empty() => u,
        _ => {
            require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
            return None;
        }
    };
    let schema = format!("u2_00d_{name}_{}", std::process::id());
    // Test sessions only: do not wait on the sync standby's flush for each commit.
    let base = PgConnectOptions::from_str(&url)
        .unwrap()
        .options([("synchronous_commit", "off")]);
    let mut c = PgConnection::connect_with(&base).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    for sql in [ROLE_LOCK, ROLES, ROLE_UNLOCK] {
        sqlx::raw_sql(sql).execute(&mut c).await.unwrap();
    }
    c.close().await.unwrap();
    let opts = base.clone().options([("search_path", schema.as_str())]);
    let mut c = PgConnection::connect_with(&opts).await.unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    for f in SQL_FILES {
        let sql = std::fs::read_to_string(dir.join(f)).unwrap();
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
    c.close().await.unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(opts)
        .await
        .unwrap();
    Some(TestDb { pool, base, schema })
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
        c.close().await.unwrap();
    }

    /// `SELECT count(*)` of a query.
    pub async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar::<_, i64>(sql)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    pub async fn allocations(&self) -> i64 {
        self.count("SELECT count(*) FROM allocation").await
    }

    /// Every allocation row, ordered by id.
    pub async fn allocation_rows(&self) -> Vec<AllocRow> {
        type Raw = (i64, i64, i64, String, bool, i32, Option<i64>, String);
        sqlx::query_as::<_, Raw>(
            "SELECT id, bar_id, trade_id, state, pinned, version, package_qty, \
             to_char(delivery_date, 'YYYY-MM-DD') FROM allocation ORDER BY id",
        )
        .fetch_all(&self.pool)
        .await
        .unwrap()
        .into_iter()
        .map(|r| AllocRow {
            id: r.0,
            bar_id: r.1,
            trade_id: r.2,
            state: r.3,
            pinned: r.4,
            version: r.5,
            package_qty: r.6,
            delivery_date: r.7,
        })
        .collect()
    }

    pub async fn trade_version(&self, trade: i64) -> i32 {
        sqlx::query_scalar::<_, i32>("SELECT version FROM trade WHERE id = $1")
            .bind(trade)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    /// `(id, version)` of every trade, ordered by id.
    pub async fn trade_versions(&self) -> Vec<(i64, i32)> {
        sqlx::query_as::<_, (i64, i32)>("SELECT id, version FROM trade ORDER BY id")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    pub async fn commodity(&self, code: &str) -> i64 {
        sqlx::query_scalar::<_, i64>("SELECT id FROM commodity WHERE code = $1")
            .bind(code)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    pub async fn legal_entity(&self, name: &str) -> i64 {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO legal_entity (name, gstin) VALUES ($1, '24AAAAA0000A1Z5') RETURNING id",
        )
        .bind(name)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    pub async fn party(&self, code: &str, display_name: &str, legal_entity: i64) -> i64 {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $2, $3) \
             RETURNING id",
        )
        .bind(code)
        .bind(display_name)
        .bind(legal_entity)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// Inserts a trade; `promised` is `None` for HOLD.
    pub async fn trade(&self, t: NewTrade<'_>) -> i64 {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
             qty_packages, tax_profile, promised_date, price_state, serial, ref, void, source, \
             trade_day) VALUES ($1, 'NORMAL', 'OUTRIGHT', $2, $3, $4, $5, '{}'::jsonb, $6::date, \
             $7, $8, $9, $10, 'ui', $11::date) RETURNING id",
        )
        .bind(t.side)
        .bind(t.party)
        .bind(t.commodity)
        .bind(t.qty)
        .bind(t.qty_packages)
        .bind(t.promised)
        .bind(if t.priced {
            "OPEN_PRICED"
        } else {
            "OPEN_UNPRICED"
        })
        .bind(t.serial)
        .bind(format!("T-{}-{}-{}", t.side, t.commodity, t.serial))
        .bind(t.void)
        .bind(t.trade_day)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    pub async fn receipt(&self, trade: i64) -> i64 {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
        )
        .bind(trade)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    pub async fn bar(
        &self,
        commodity: i64,
        receipt: i64,
        seq: i32,
        bar_no: &str,
        weight: i64,
    ) -> i64 {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO bar (commodity_id, lot, seq, bar_no, weight, receipt_id) \
             VALUES ($1, 'L' || $1::text, $2, $3, $4, $5) RETURNING id",
        )
        .bind(commodity)
        .bind(seq)
        .bind(bar_no)
        .bind(weight)
        .bind(receipt)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    pub async fn allocation(&self, bar: i64, trade: i64, state: &str, pinned: bool) -> i64 {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO allocation (bar_id, trade_id, state, pinned, delivery_date) \
             VALUES ($1, $2, $3, $4, '2026-12-01') RETURNING id",
        )
        .bind(bar)
        .bind(trade)
        .bind(state)
        .bind(pinned)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    pub async fn exec(&self, sql: &'static str, id: i64) {
        sqlx::query(sql).bind(id).execute(&self.pool).await.unwrap();
    }

    pub async fn outbox_reallot(&self, trade: i64, version: i32, state: &str) {
        sqlx::query(
            "INSERT INTO outbox (kind, payload, state) VALUES ('reallot', \
             jsonb_build_object('trade_id', $1::bigint, 'version', $2::int), $3)",
        )
        .bind(trade)
        .bind(version)
        .bind(state)
        .execute(&self.pool)
        .await
        .unwrap();
    }
}

/// One `allocation` row as read back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocRow {
    pub id: i64,
    pub bar_id: i64,
    pub trade_id: i64,
    pub state: String,
    pub pinned: bool,
    pub version: i32,
    pub package_qty: Option<i64>,
    pub delivery_date: String,
}

/// Trade columns the tests vary.
#[derive(Clone, Copy)]
pub struct NewTrade<'a> {
    pub side: &'a str,
    pub party: i64,
    pub commodity: i64,
    pub qty: i64,
    pub qty_packages: Option<i64>,
    pub promised: Option<&'a str>,
    pub priced: bool,
    pub serial: i32,
    pub void: bool,
    pub trade_day: &'a str,
}

/// A due, priced, open silver sell trade of `party`.
pub fn sell<'a>(party: i64, commodity: i64, serial: i32, qty: i64) -> NewTrade<'a> {
    NewTrade {
        side: "sell",
        party,
        commodity,
        qty,
        qty_packages: Some(2),
        promised: Some("2026-12-01"),
        priced: true,
        serial,
        void: false,
        trade_day: "2026-11-30",
    }
}

/// The seed most tests share: one legal co, buyer `Usha` and supplier `Mohan`, and a silver and a
/// gold receipt from a buy trade of Mohan.
pub struct World {
    pub silver: i64,
    pub gold: i64,
    pub le: i64,
    pub usha: i64,
    pub mohan: i64,
    pub silver_receipt: i64,
    pub gold_receipt: i64,
}

impl World {
    pub async fn seed(db: &TestDb) -> World {
        let silver = db.commodity("silver").await;
        let gold = db.commodity("gold").await;
        let le = db.legal_entity("Toolaah Pvt Ltd").await;
        let usha = db.party("USHA", "Usha Jewellers", le).await;
        let mohan = db.party("MOHAN", "Mohan Bullion", le).await;
        let mut buy = sell(mohan, silver, 900, 30_000_000);
        buy.side = "buy";
        let buy_silver = db.trade(buy).await;
        let mut buy = sell(mohan, gold, 901, 10_000_000);
        buy.side = "buy";
        let buy_gold = db.trade(buy).await;
        World {
            silver,
            gold,
            le,
            usha,
            mohan,
            silver_receipt: db.receipt(buy_silver).await,
            gold_receipt: db.receipt(buy_gold).await,
        }
    }
}

/// `Clock` whose IST date is always `TODAY` and whose monotonic time never moves.
pub struct FixedClock;

impl Clock for FixedClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(0)
    }

    fn today_ist(&self) -> IstDate {
        TODAY
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

pub fn clock() -> Arc<dyn Clock> {
    Arc::new(FixedClock)
}

/// Test solver: for each trade in input order, keeps its pins (on bars in `input.bars`), then adds
/// unused bars in input order until the trade's qty is covered.
pub struct Greedy;

impl AllocEngine for Greedy {
    fn solve(&self, input: &SolveInput) -> Result<Plan, SolveErr> {
        let mut plan = Plan::default();
        let pinned = |id| input.pins.iter().any(|p| p.bar_id == id);
        let weight = |id| {
            input
                .bars
                .iter()
                .find(|b| b.id == id)
                .map_or(0, |b| b.weight.e4())
        };
        for t in &input.trades {
            let mut have = 0;
            for p in input.pins.iter().filter(|p| p.trade_id == t.id) {
                plan.lines.push(PlanLine::new(p.bar_id, t.id, true));
                have += weight(p.bar_id);
            }
            for b in &input.bars {
                if have >= t.qty.e4() {
                    break;
                }
                if pinned(b.id) || plan.lines.iter().any(|l| l.bar_id == b.id) {
                    continue;
                }
                plan.lines.push(PlanLine::new(b.id, t.id, false));
                have += b.weight.e4();
            }
        }
        Ok(plan)
    }
}

/// `Greedy`, but `Infeasible` when a trade's qty is not covered, as M11 answers.
pub struct Covering;

impl AllocEngine for Covering {
    fn solve(&self, input: &SolveInput) -> Result<Plan, SolveErr> {
        let plan = Greedy.solve(input)?;
        for t in &input.trades {
            let have: i64 = plan
                .lines
                .iter()
                .filter(|l| l.trade_id == t.id)
                .filter_map(|l| input.bars.iter().find(|b| b.id == l.bar_id))
                .map(|b| b.weight.e4())
                .sum();
            if have < t.qty.e4() {
                return Err(SolveErr::Infeasible);
            }
        }
        Ok(plan)
    }
}

/// `CapLog` that records every hit (CR-106).
#[derive(Clone, Default)]
pub struct RecordingCapLog(Arc<Mutex<Vec<CapHit>>>);

impl RecordingCapLog {
    pub fn hits(&self) -> Vec<CapHit> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl CapLog for RecordingCapLog {
    fn cap_hit(&self, hit: CapHit) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(hit);
    }
}

pub fn qty(e4: i64) -> Qty {
    Qty::from_e4(e4)
}

/// `Db` port over the test pool: each `tx` is a READ COMMITTED sqlx txn.
pub struct PoolDb(pub PgPool);

#[async_trait]
impl Db for PoolDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        Ok(Box::new(begin(&self.0).await))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// Opens a test `Tx` on the pool.
pub async fn begin(pool: &PgPool) -> PoolTx {
    PoolTx(
        pool.begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
            .await
            .unwrap(),
    )
}

/// `Tx` port over one sqlx txn; dropping it without `commit` rolls back.
pub struct PoolTx(Transaction<'static, Postgres>);

fn db_err(e: sqlx::Error) -> Error {
    Error::new(ErrorCode::Internal, format!("test db: {e}"))
}

fn bind<'q>(
    mut q: Query<'q, Postgres, PgArguments>,
    params: &[Param],
) -> Query<'q, Postgres, PgArguments> {
    for p in params {
        q = match *p {
            Param::I64(v) => q.bind(v),
            Param::Text(ref v) => q.bind(v.to_string()),
            Param::Bool(v) => q.bind(v),
        };
    }
    q
}

#[async_trait]
impl Tx for PoolTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.0.commit().await.map_err(db_err)
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        bind(sqlx::query(sql), params)
            .execute(&mut *self.0)
            .await
            .map(|d| d.rows_affected())
            .map_err(db_err)
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        let row = bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.0)
            .await
            .map_err(db_err)?;
        row.map(|r| r.try_get::<i64, _>(0).map_err(db_err))
            .transpose()
    }
}
