//! Test-only harness, modelled on `tests/pg/support.rs`: a fresh schema per test with every
//! migration applied, a `Db` / `Tx` over sqlx that maps errors like `toolaah-db`'s `PgTx`, a
//! recording `Ledger`, an `Idem` that finishes through the caller's `Tx`, fixed `Settings`, and an
//! owner-role seed that commits on a second connection just before the step 6 net INSERT.

#[path = "../../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sqlx::postgres::{PgArguments, PgConnectOptions, PgPoolOptions};
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool, Postgres, Row, Transaction};
use toolaah_delivery::delivery_net::{
    DEFAULT_ISSUER_KEY, DeliveryNet, FR60_DELIVERY_JID_KEY, Fr55Extra, NET_INSERT_SQL, NetFr55,
};
use toolaah_ports::{
    Claim, Db, Error, ErrorCode, Idem, IstDate, Ledger, Mono, NewEvent, Param, Setting, Settings,
    StoredResult, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{CommodityId, EventSeq, Money, PartyId, Qty, Version};

/// Serialises the files that create or alter cluster-wide roles (0014, 0110) across tests and
/// concurrent runs; same key as the other raw-SQL harnesses.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";
/// Serialises the schema drops: one `DROP SCHEMA … CASCADE` locks every object of the schema, and
/// a dozen at once overflow the shared lock table (53200 out of shared memory).
const DROP_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_drop'))";

/// Test-only: the claim row the fence reads (`attempt_id` 1).
pub const CLAIM_SEED_SQL: &str = "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) VALUES ($1, 'IN_PROGRESS', 1, 1, now() + interval '1 minute')";
/// Test-only `Idem::finish`: claim DONE with the stored status, in the caller's txn.
const FINISH_SQL: &str = "UPDATE msg_claim SET state = 'DONE', http_status = $2::int, result = $3::jsonb, updated_at = now() WHERE key = $1 AND attempt_id = $4::int";

/// A fresh schema on the test database with every migration applied, and a pool on it.
pub struct TestDb {
    pub pool: PgPool,
    pub schema: String,
    base: PgConnectOptions,
    seed: Arc<Mutex<Option<String>>>,
    pub ledger: Arc<RecordingLedger>,
    pub fr55: Arc<RecordingFr55>,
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

    /// The flow over this schema, issuer `issuer`.
    pub fn flow(&self, issuer: i64) -> DeliveryNet {
        DeliveryNet::new(
            Arc::new(TestPgDb {
                pool: self.pool.clone(),
                seed: self.seed.clone(),
            }),
            Arc::new(TestIdem),
            self.ledger.clone(),
            Arc::new(PgSettings(HashMap::from([
                (
                    FR60_DELIVERY_JID_KEY,
                    "\"120363000000000002@g.us\"".to_owned(),
                ),
                (DEFAULT_ISSUER_KEY, issuer.to_string()),
            ]))),
            self.fr55.clone(),
        )
    }
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema, then every `contracts/sql/*.sql` in name
/// order; `None` when it is unset. The URL's role must be able to apply the migrations (0110 grants
/// `pg_monitor`; 0204 revokes TRIGGER before 0205 creates triggers), i.e. the owner / superuser.
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("u262_{name}_{}", std::process::id());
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
        ledger: Arc::new(RecordingLedger::default()),
        fr55: Arc::new(RecordingFr55::default()),
    })
}

/// `Db` that hands out [`TestPgTx`] from the pool.
struct TestPgDb {
    pool: PgPool,
    seed: Arc<Mutex<Option<String>>>,
}

#[async_trait]
impl Db for TestPgDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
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
    pub fn actions(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .map(|e| e.action.clone())
            .collect()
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

/// FR-55 seam that only records `(trade, extra_e4)`; it writes nothing.
#[derive(Default)]
pub struct RecordingFr55 {
    pub calls: Mutex<Vec<(i64, i64)>>,
}

#[async_trait]
impl NetFr55 for RecordingFr55 {
    async fn bill_extra(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        _at: UtcTime,
        extra: &Fr55Extra,
    ) -> Result<Vec<NewEvent>, Error> {
        self.calls
            .lock()
            .unwrap()
            .push((extra.trade_id.get(), extra.extra.e4()));
        Ok(Vec::new())
    }
}

/// `Idem` with attempt 1 IN_PROGRESS (the seeded `msg_claim` row); `finish` marks the row DONE in
/// the caller's txn.
struct TestIdem;

#[async_trait]
impl Idem for TestIdem {
    async fn claim(&self, _key: &str, _t0: Mono) -> Result<Claim, Error> {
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
        Ok(None)
    }

    async fn sweep(&self) -> Result<u32, Error> {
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
        [0; 32]
    }

    async fn release_own(&self, _pairs: &[(String, i32)]) -> Result<(), Error> {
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

/// Seeded masters: party, silver, issuer and two DOs.
pub struct Masters {
    pub party: i64,
    pub silver: i64,
    pub issuer: i64,
    pub do_new: i64,
    pub do_old: i64,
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
    let do_old = one("INSERT INTO doc (kind, current_ver) VALUES ('DO', 1) RETURNING id")
        .fetch_one(pool)
        .await
        .unwrap();
    let do_new = one("INSERT INTO doc (kind, current_ver) VALUES ('DO', 1) RETURNING id")
        .fetch_one(pool)
        .await
        .unwrap();
    Masters {
        party,
        silver,
        issuer,
        do_new,
        do_old,
    }
}

/// Inserts a sell trade of `qty` numbered `serial`; returns its id.
pub async fn trade(pool: &PgPool, m: &Masters, qty: i64, serial: i32) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         tax_profile, price_state, serial, ref, source, trade_day) \
         VALUES ('sell', 'silver', 'OUTRIGHT', $1, $2, $3, '{}'::jsonb, 'OPEN_PRICED', $4, \
         'S-' || $4::text, 'ui', DATE '2026-12-01') RETURNING id",
    )
    .bind(m.party)
    .bind(m.silver)
    .bind(qty)
    .bind(serial)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Inserts a receipt, a bar of `weight` and one peti allocation of `trade` in `state`, stamped
/// `do_id`; returns its id.
pub async fn peti(
    pool: &PgPool,
    m: &Masters,
    trade: i64,
    weight: i64,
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
         VALUES ($1, $2, $3, DATE '2026-12-02', 300000, $4) RETURNING id",
    )
    .bind(bar)
    .bind(trade)
    .bind(state)
    .bind(do_id)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Seeds the claim row of `key`.
pub async fn claim(pool: &PgPool, key: &str) {
    sqlx::query(CLAIM_SEED_SQL)
        .bind(key)
        .execute(pool)
        .await
        .unwrap();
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
    pub outbox: i64,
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
        outbox: n("SELECT count(*) FROM outbox").await,
    }
}
