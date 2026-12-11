//! Test-only harness, copied from `tests/delivery_net/pg/support.rs` and adapted to drive
//! `PgDelivery` as `Arc<dyn DeliveryService>`: a fresh schema per test with every migration
//! applied, a `Db` / `Tx` over sqlx that maps errors like `toolaah-db`'s `PgTx` and counts `tx()`
//! calls, a recording `Ledger`, an `Idem` that counts its calls and finishes through the caller's
//! `Tx`, fixed `Settings` and `Clock`, and an owner-role seed that commits on a second connection
//! just before the step 6 net INSERT.

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sqlx::postgres::{PgArguments, PgConnectOptions, PgPoolOptions};
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool, Postgres, Row, Transaction};
use toolaah_delivery::delivery_net::{DEFAULT_ISSUER_KEY, FR60_DELIVERY_JID_KEY, NET_INSERT_SQL};
use toolaah_delivery::extra_short::carry_settle_ask_hook::{AskOpen, CarrySettleAskHook};
use toolaah_delivery::extra_short::{ExtraRates, ExtraShortStore, Settlement, TradeRow};
use toolaah_delivery::pg::{PgDelivery, PgNetFr55};
use toolaah_ports::{
    Claim, Clock, Db, DeliveryService, Error, ErrorCode, Idem, IstDate, Ledger, Mono, NewEvent,
    Param, Setting, Settings, Source, StoredResult, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{AllocationId, CommodityId, EventSeq, Money, PartyId, Qty, TradeId, Version};

/// Serialises the files that create or alter cluster-wide roles (0014, 0110) across tests and
/// concurrent runs; same key as the other raw-SQL harnesses.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";
/// Serialises the schema drops (53200 out of shared memory otherwise).
const DROP_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_drop'))";

/// Test-only: the claim row the fence reads (`attempt_id` 1).
const CLAIM_SEED_SQL: &str = "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) VALUES ($1, 'IN_PROGRESS', 1, 1, now() + interval '1 minute')";
/// Test-only `Idem::finish`: claim DONE with the stored status, in the caller's txn.
const FINISH_SQL: &str = "UPDATE msg_claim SET state = 'DONE', http_status = $2::int, result = $3::jsonb, updated_at = now() WHERE key = $1 AND attempt_id = $4::int";

/// One peti: 30 kg in 1e-4 kg.
pub const PETI: i64 = 300_000;
/// 2027-01-15 03:00 UTC, an arbitrary fixed instant.
pub const NOW: i64 = 1_800_000_000_000_000;
/// The date allocations are seeded with (the DO date); `allocation.delivery_date` is NOT NULL.
pub const DO_DATE: &str = "2027-01-10";
/// The physical handover date the tests release with.
pub const HANDOVER: IstDate = IstDate {
    year: 2027,
    month: 1,
    day: 15,
};
pub const JID: &str = "120363000000000002@g.us";

/// A fresh schema on the test database with every migration applied, and a pool on it.
pub struct TestDb {
    pub pool: PgPool,
    schema: String,
    base: PgConnectOptions,
    seed: Arc<Mutex<Option<String>>>,
    /// `Db::tx` calls of every service built on this schema.
    pub txs: Arc<AtomicUsize>,
    pub ledger: Arc<RecordingLedger>,
    pub idem: Arc<RecordingIdem>,
}

impl TestDb {
    /// Drops the schema; call at the end of a passing test.
    pub async fn drop_schema(self) {
        self.pool.close().await;
        let mut c = PgConnection::connect_with(&self.base).await.unwrap();
        // The session lock is released when `c` closes.
        sqlx::raw_sql(DROP_LOCK).execute(&mut c).await.unwrap();
        sqlx::raw_sql(AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS {} CASCADE",
            self.schema
        )))
        .execute(&mut c)
        .await
        .unwrap();
        c.close().await.unwrap();
    }

    /// `sql` commits on its own connection right before the next step 6 net INSERT runs, i.e.
    /// after the step 3 fast path read: a concurrent handover that won the key.
    pub fn seed_before_net_insert(&self, sql: String) {
        *self.seed.lock().unwrap() = Some(sql);
    }

    /// The seed is still waiting: no net INSERT has run yet.
    pub fn seed_pending(&self) -> bool {
        self.seed.lock().unwrap().is_some()
    }

    fn db(&self) -> Arc<dyn Db> {
        Arc::new(TestPgDb {
            pool: self.pool.clone(),
            seed: self.seed.clone(),
            txs: self.txs.clone(),
        })
    }

    fn base(&self) -> PgDelivery<NoTrades> {
        PgDelivery::new(
            self.db(),
            self.ledger.clone(),
            Arc::new(FixedClock),
            NoTrades,
            Arc::new(NoAsk),
        )
    }

    fn net_ports(&self, issuer: i64) -> (Arc<dyn Idem>, Arc<dyn Settings>) {
        let settings = PgSettings(HashMap::from([
            (FR60_DELIVERY_JID_KEY, format!("\"{JID}\"")),
            (DEFAULT_ISSUER_KEY, issuer.to_string()),
        ]));
        (self.idem.clone(), Arc::new(settings))
    }

    /// `PgDelivery::new` only: the v053 service.
    pub fn plain(&self) -> Arc<dyn DeliveryService> {
        Arc::new(self.base())
    }

    /// `PgDelivery::new(..).with_delivery_net(enabled, ..)` with the refusing [`PgNetFr55`].
    pub fn service(&self, enabled: bool, issuer: i64) -> Arc<dyn DeliveryService> {
        let (idem, settings) = self.net_ports(issuer);
        Arc::new(
            self.base()
                .with_delivery_net(enabled, idem, settings, Arc::new(PgNetFr55)),
        )
    }
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema, then every `contracts/sql/*.sql` in name
/// order; `None` when it is unset. The URL's role must be able to apply the migrations, i.e. the
/// owner / superuser.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("cr076_{name}_{}", std::process::id());
    let base = PgConnectOptions::from_str(&url).unwrap();
    let mut c = PgConnection::connect_with(&base).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    let opts = base.clone().options([("search_path", schema.as_str())]);
    let mut lock = PgConnection::connect_with(&base).await.unwrap();
    let mut c = PgConnection::connect_with(&opts).await.unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "sql"))
        .collect();
    files.sort();
    for f in files {
        let sql = std::fs::read_to_string(&f).unwrap();
        let lower = sql.to_lowercase();
        let roles = lower.contains("create role") || lower.contains("alter role");
        if roles {
            sqlx::raw_sql(APPLY_LOCK).execute(&mut lock).await.unwrap();
        }
        let applied = sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut c).await;
        if roles {
            sqlx::raw_sql(APPLY_UNLOCK)
                .execute(&mut lock)
                .await
                .unwrap();
        }
        if let Err(e) = applied {
            panic!(
                "apply {}: {e} (TOOLAAH_TEST_DB_URL must name the migration owner role)",
                f.display()
            );
        }
    }
    // The shared test database can take minutes to hand out a connection under factory load.
    let pool = PgPoolOptions::new()
        .max_connections(6)
        .acquire_timeout(Duration::from_secs(600))
        .connect_with(opts)
        .await
        .unwrap();
    Some(TestDb {
        pool,
        schema,
        base,
        seed: Arc::new(Mutex::new(None)),
        txs: Arc::new(AtomicUsize::new(0)),
        ledger: Arc::new(RecordingLedger::default()),
        idem: Arc::new(RecordingIdem::default()),
    })
}

/// `Db` that hands out [`TestPgTx`] from the pool and counts the calls.
struct TestPgDb {
    pool: PgPool,
    seed: Arc<Mutex<Option<String>>>,
    txs: Arc<AtomicUsize>,
}

#[async_trait]
impl Db for TestPgDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        self.txs.fetch_add(1, Ordering::SeqCst);
        let tx = self.pool.begin().await.map_err(map)?;
        Ok(Box::new(TestPgTx {
            tx,
            pool: self.pool.clone(),
            seed: self.seed.clone(),
        }))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// `Tx` over a sqlx transaction; binds `Param` and maps SQLSTATE the way `toolaah-db`'s `PgTx`
/// does (`Error::new(code, format!("db: {e}"))`). Dropping it without `commit` rolls back.
struct TestPgTx {
    tx: Transaction<'static, Postgres>,
    pool: PgPool,
    seed: Arc<Mutex<Option<String>>>,
}

impl TestPgTx {
    async fn before(&mut self, sql: &'static str) {
        if sql != NET_INSERT_SQL {
            return;
        }
        let seed = self.seed.lock().unwrap().take();
        if let Some(seed) = seed {
            let mut c = self.pool.acquire().await.unwrap();
            sqlx::raw_sql(AssertSqlSafe(seed))
                .execute(&mut *c)
                .await
                .unwrap();
        }
    }
}

#[async_trait]
impl Tx for TestPgTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.tx.commit().await.map_err(map)
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        self.before(sql).await;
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
        self.before(sql).await;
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

/// `Ledger` that keeps every appended event (the M02 chain is not under test here).
#[derive(Default)]
pub struct RecordingLedger {
    events: Mutex<Vec<NewEvent>>,
}

impl RecordingLedger {
    pub fn events(&self) -> Vec<NewEvent> {
        self.events.lock().unwrap().clone()
    }

    pub fn actions(&self) -> Vec<String> {
        self.events().into_iter().map(|e| e.action).collect()
    }
}

#[async_trait]
impl Ledger for RecordingLedger {
    async fn append(&self, _tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        let mut events = self.events.lock().unwrap();
        events.push(event);
        Ok(EventSeq::new(i64::try_from(events.len()).unwrap()))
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

/// `Idem` with attempt 1 IN_PROGRESS (the seeded `msg_claim` row) that counts every call; `finish`
/// marks the row DONE in the caller's txn.
#[derive(Default)]
pub struct RecordingIdem {
    calls: AtomicUsize,
}

impl RecordingIdem {
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn hit(&self) {
        self.calls.fetch_add(1, Ordering::SeqCst);
    }
}

#[async_trait]
impl Idem for RecordingIdem {
    async fn claim(&self, _key: &str, _t0: Mono) -> Result<Claim, Error> {
        self.hit();
        Ok(Claim::InProgress {
            lease: Mono::from_duration(Duration::from_secs(60)),
            attempt_id: 1,
        })
    }

    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &str,
        attempt_id: i32,
        result: StoredResult,
    ) -> Result<(), Error> {
        self.hit();
        let rows = tx
            .execute(
                FINISH_SQL,
                &[
                    Param::Text(key.to_owned().into()),
                    Param::I64(i64::from(result.http_status.unwrap_or(200))),
                    Param::Text(result.result.unwrap_or_default().into()),
                    Param::I64(i64::from(attempt_id)),
                ],
            )
            .await?;
        if rows != 1 {
            return Err(Error::new(ErrorCode::ClaimLeaseLost, "claim moved"));
        }
        Ok(())
    }

    async fn cas_takeover(&self, _key: &str) -> Result<Option<i32>, Error> {
        self.hit();
        Ok(None)
    }

    async fn sweep(&self) -> Result<u32, Error> {
        self.hit();
        Ok(0)
    }

    fn dup_key(
        &self,
        _party_id: PartyId,
        _commodity_id: CommodityId,
        _qty: Qty,
        _premium_paise: Option<Money>,
        _trade_day: IstDate,
    ) -> [u8; 32] {
        self.hit();
        [0; 32]
    }

    async fn release_own(&self, _pairs: &[(String, i32)]) -> Result<(), Error> {
        self.hit();
        Ok(())
    }
}

struct PgSettings(HashMap<&'static str, String>);

#[async_trait]
impl Settings for PgSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        self.0
            .get(key)
            .map(|v| Setting::new(key, Version::INITIAL, v.clone()))
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "no such setting"))
    }

    async fn set(
        &self,
        _ctx: &WriteCtx,
        _key: &str,
        _expected: Version,
        _value: String,
    ) -> Result<Setting, Error> {
        Err(Error::new(ErrorCode::Internal, "not used"))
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

/// `ExtraShortStore` that is never reached on the handover paths.
pub struct NoTrades;

#[async_trait]
impl ExtraShortStore for NoTrades {
    async fn lock_trade(
        &self,
        _tx: &mut Box<dyn Tx>,
        _id: TradeId,
    ) -> Result<Option<TradeRow>, Error> {
        Ok(None)
    }

    async fn extra_rates(&self, _tx: &mut Box<dyn Tx>, _id: TradeId) -> Result<ExtraRates, Error> {
        Err(Error::new(ErrorCode::Internal, "not reached"))
    }

    async fn save(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        _s: &Settlement,
    ) -> Result<(), Error> {
        Err(Error::new(ErrorCode::Internal, "not reached"))
    }
}

/// Ask hook that is never reached on the handover paths.
pub struct NoAsk;

#[async_trait]
impl CarrySettleAskHook for NoAsk {
    async fn open_ask(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        _trade_id: TradeId,
        _short_qty: Qty,
    ) -> Result<AskOpen, Error> {
        Err(Error::new(ErrorCode::Internal, "not reached"))
    }
}

/// A WA context with `msg_id` = `key`, or none.
pub fn ctx(key: Option<&str>) -> WriteCtx {
    let mut ctx = WriteCtx::new(Source::Wa, "919800000001");
    ctx.msg_id = key.map(str::to_owned);
    ctx
}

pub fn aids(ids: &[i64]) -> Vec<AllocationId> {
    ids.iter().copied().map(AllocationId::new).collect()
}

/// Seeded masters: party, silver, issuer and three DOs.
pub struct Masters {
    pub party: i64,
    pub silver: i64,
    pub issuer: i64,
    pub do_new: i64,
    pub do_old: i64,
    pub do_other: i64,
}

pub async fn masters(pool: &PgPool) -> Masters {
    let one = |sql: &'static str| sqlx::query_scalar::<_, i64>(sql);
    let le = one(
        "INSERT INTO legal_entity (name, gstin) VALUES ('LKS', '24AAAAA0000A1Z5') RETURNING id",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let party = sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) VALUES ('P1', 'Party 1', $1) RETURNING id",
    )
    .bind(le)
    .fetch_one(pool)
    .await
    .unwrap();
    let silver = one("SELECT id FROM commodity WHERE code = 'silver'")
        .fetch_one(pool)
        .await
        .unwrap();
    let issuer = one(
        "INSERT INTO issuer (legal_co, gstin, fy_series) VALUES ('LKS', '24AAAAA0000A1Z5', 'LKS') RETURNING id",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let new_do = || one("INSERT INTO doc (kind, current_ver) VALUES ('DO', 1) RETURNING id");
    let do_old = new_do().fetch_one(pool).await.unwrap();
    let do_new = new_do().fetch_one(pool).await.unwrap();
    let do_other = new_do().fetch_one(pool).await.unwrap();
    Masters {
        party,
        silver,
        issuer,
        do_new,
        do_old,
        do_other,
    }
}

/// Inserts a `side` trade of `qty` numbered `serial`; returns its id.
pub async fn trade_side(pool: &PgPool, m: &Masters, side: &str, qty: i64, serial: i32) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         tax_profile, price_state, serial, ref, source, trade_day) \
         VALUES ($5, 'silver', 'OUTRIGHT', $1, $2, $3, '{}'::jsonb, 'OPEN_PRICED', $4, \
         'S-' || $4::text, 'ui', DATE '2026-12-01') RETURNING id",
    )
    .bind(m.party)
    .bind(m.silver)
    .bind(qty)
    .bind(serial)
    .bind(side)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Inserts a sell trade of `qty` numbered `serial`; returns its id.
pub async fn trade(pool: &PgPool, m: &Masters, qty: i64, serial: i32) -> i64 {
    trade_side(pool, m, "sell", qty, serial).await
}

/// Inserts a receipt, a bar of `weight` and one allocation of `trade` in `state` on [`DO_DATE`],
/// `package_qty` [`PETI`] when `peti`, stamped `do_id` (test seed: nothing on main stamps it before
/// a handover); returns its id.
pub async fn alloc(
    pool: &PgPool,
    m: &Masters,
    trade: i64,
    weight: i64,
    peti: bool,
    state: &str,
    do_id: Option<i64>,
) -> i64 {
    let receipt: i64 = sqlx::query_scalar(
        "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
    )
    .bind(trade)
    .fetch_one(pool)
    .await
    .unwrap();
    let bar: i64 = sqlx::query_scalar(
        "INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id) \
         VALUES ($1, gen_random_uuid()::text, 1, $2, $3, 'MMTC', $4) RETURNING id",
    )
    .bind(m.silver)
    .bind(weight)
    .bind(receipt)
    .bind(m.party)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query_scalar(
        "INSERT INTO allocation (bar_id, trade_id, state, delivery_date, package_qty, do_id) \
         VALUES ($1, $2, $3, $4::date, $5, $6) RETURNING id",
    )
    .bind(bar)
    .bind(trade)
    .bind(state)
    .bind(DO_DATE)
    .bind(peti.then_some(PETI))
    .bind(do_id)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// A booked (COMMITTED) peti allocation of `trade` stamped `do_id`.
pub async fn peti(pool: &PgPool, m: &Masters, trade: i64, weight: i64, do_id: i64) -> i64 {
    alloc(pool, m, trade, weight, true, "COMMITTED", Some(do_id)).await
}

/// Seeds the claim row of `key`.
pub async fn claim(pool: &PgPool, key: &str) {
    sqlx::query(CLAIM_SEED_SQL)
        .bind(key)
        .execute(pool)
        .await
        .unwrap();
}

/// The `msg_claim` state of `key`, if the row exists.
pub async fn claim_state(pool: &PgPool, key: &str) -> Option<String> {
    sqlx::query_scalar("SELECT state FROM msg_claim WHERE key = $1")
        .bind(key)
        .fetch_optional(pool)
        .await
        .unwrap()
}

/// `(state, delivery_date as YYYY-MM-DD, version, do_id)` of an allocation.
pub type AllocRow = (String, String, i32, Option<i64>);

pub async fn row(pool: &PgPool, id: i64) -> AllocRow {
    sqlx::query_as(
        "SELECT state, to_char(delivery_date, 'YYYY-MM-DD'), version, do_id FROM allocation WHERE id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Every allocation row, by id.
pub async fn rows(pool: &PgPool) -> Vec<AllocRow> {
    sqlx::query_as(
        "SELECT state, to_char(delivery_date, 'YYYY-MM-DD'), version, do_id FROM allocation ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Row counts the zero-write assertions compare.
#[derive(Debug, PartialEq, Eq)]
pub struct Counts {
    pub released: i64,
    pub nets: i64,
    pub members: i64,
    pub credits: i64,
    pub links: i64,
    pub asks: i64,
    pub claims: i64,
    pub excess: i64,
    pub lines: i64,
}

pub async fn counts(pool: &PgPool) -> Counts {
    let n = |sql: &'static str| async move {
        sqlx::query_scalar::<_, i64>(sql)
            .fetch_one(pool)
            .await
            .unwrap()
    };
    Counts {
        released: n("SELECT count(*) FROM allocation WHERE state = 'RELEASED'").await,
        nets: n("SELECT count(*) FROM delivery_net").await,
        members: n("SELECT count(*) FROM delivery_net_trade").await,
        credits: n("SELECT count(*) FROM delivery_net_credit").await,
        links: n("SELECT count(*) FROM delivery_net_invoice").await,
        asks: n("SELECT count(*) FROM ask").await,
        claims: n("SELECT count(*) FROM msg_claim").await,
        excess: n("SELECT count(*) FROM excess_entry").await,
        lines: n("SELECT count(*) FROM invoice_line").await,
    }
}

/// Owner-role seed, one committed txn: a live net of `do_id` over `members` (`(trade, d_e4)`,
/// one peti each), each trade already holding a RELEASED peti allocation stamped `do_id` (M6),
/// moved to `status` through the allowed transition. Returns the net id.
pub async fn seed_live_net(
    pool: &PgPool,
    m: &Masters,
    do_id: i64,
    members: &[(i64, i64)],
    status: &str,
) -> i64 {
    let net_e4: i64 = members.iter().map(|x| x.1).sum();
    let petis = i32::try_from(members.len()).unwrap();
    let w_e4 = PETI * i64::from(petis);
    let mut c = pool.begin().await.unwrap();
    let net: i64 = sqlx::query_scalar(
        "INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) \
         VALUES ($1, $2, 'sell', $3, $4, $5, $6, 'AWAIT_PICK') RETURNING id",
    )
    .bind(do_id)
    .bind(m.party)
    .bind(m.silver)
    .bind(net_e4)
    .bind(petis)
    .bind(w_e4)
    .fetch_one(&mut *c)
    .await
    .unwrap();
    for &(trade, d) in members {
        sqlx::query(
            "INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) \
             VALUES ($1, $2, 1, $3, $4, $5)",
        )
        .bind(net)
        .bind(trade)
        .bind(PETI)
        .bind(d)
        .bind(-d)
        .execute(&mut *c)
        .await
        .unwrap();
    }
    c.commit().await.unwrap();
    if status != "AWAIT_PICK" {
        sqlx::query("UPDATE delivery_net SET status = $2 WHERE id = $1")
            .bind(net)
            .bind(status)
            .execute(pool)
            .await
            .unwrap();
    }
    net
}
