//! Test-only harness, copied from `tests/delivery_net/pg/support.rs` and cut to what the fence tests
//! need: a fresh schema per test with every migration applied, a `Db` / `Tx` over sqlx that maps
//! errors like `toolaah-db`'s `PgTx`, a recording `Ledger`, and an `Idem` with a chosen attempt that
//! finishes through the caller's `Tx`.

#[path = "../../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sqlx::postgres::{PgArguments, PgConnectOptions, PgPoolOptions};
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool, Postgres, Row, Transaction};
use toolaah_delivery::carry_settle_ask::{
    CarrySettlePicks, ShortSettleIssue, ShortSettleNote, ShortSettleNoteOutcome,
};
use toolaah_ports::{
    Claim, Db, Error, ErrorCode, Idem, IstDate, Ledger, Mono, NewEvent, Param, StoredResult, Tx,
};
use toolaah_types::{CommodityId, EventSeq, Money, PartyId, Qty};

/// Serialises the files that create or alter cluster-wide roles (0014, 0110) across tests and
/// concurrent runs; same key as the other raw-SQL harnesses.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";

/// Test-only: the claim row the fence reads (`attempt_id` 1).
const CLAIM_SEED_SQL: &str = "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) VALUES ($1, 'IN_PROGRESS', 1, 1, now() + interval '1 minute')";
/// Test-only `Idem::finish`: claim DONE with the stored status, in the caller's txn.
const FINISH_SQL: &str = "UPDATE msg_claim SET state = 'DONE', http_status = $2::int, result = $3::jsonb, updated_at = now() WHERE key = $1 AND attempt_id = $4::int";

/// A fresh schema on the test database with every migration applied, and a pool on it.
pub struct TestDb {
    pub pool: PgPool,
    schema: String,
    base: PgConnectOptions,
    pub ledger: Arc<RecordingLedger>,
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

    /// The picks over this schema; `Idem::claim` hands out `attempt_id`.
    pub fn picks(&self, attempt_id: i32) -> CarrySettlePicks {
        CarrySettlePicks::new(
            Arc::new(TestPgDb {
                pool: self.pool.clone(),
            }),
            Arc::new(TestIdem { attempt_id }),
            self.ledger.clone(),
            Arc::new(NoNote),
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
    let schema = format!("u256_{name}_{}", std::process::id());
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
        ledger: Arc::new(RecordingLedger::default()),
    })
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

/// `Tx` over a sqlx transaction; binds `Param` and maps SQLSTATE the way `toolaah-db`'s `PgTx`
/// does (`Error::new(code, format!("db: {e}"))`). Dropping it without `commit` rolls back.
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

/// `Ledger` that keeps every appended event (the M02 chain is not under test here).
#[derive(Default)]
pub struct RecordingLedger {
    events: Mutex<Vec<NewEvent>>,
}

impl RecordingLedger {
    /// The `after` JSON of every appended event, in order.
    pub fn afters(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .map(|e| e.after.clone().unwrap_or_default())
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

/// The carry pick never calls the note seam.
struct NoNote;

#[async_trait]
impl ShortSettleNote for NoNote {
    async fn issue(
        &self,
        _tx: &mut Box<dyn Tx>,
        _req: &ShortSettleIssue,
    ) -> Result<ShortSettleNoteOutcome, Error> {
        Err(Error::new(ErrorCode::Internal, "not used"))
    }
}

/// `Idem` whose claim is IN_PROGRESS at `attempt_id`; `finish` marks the seeded row DONE in the
/// caller's txn.
struct TestIdem {
    attempt_id: i32,
}

#[async_trait]
impl Idem for TestIdem {
    async fn claim(&self, _key: &str, _t0: Mono) -> Result<Claim, Error> {
        Ok(Claim::InProgress {
            lease: Mono::from_duration(Duration::from_secs(60)),
            attempt_id: self.attempt_id,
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

/// Owner-role seed, one committed txn: a party, a sell trade of `qty` with no allocations (so
/// `pending = qty`), its OPEN `carry_settle` ask, and the `msg_claim` row of `key` at attempt 1.
/// Returns `(trade id, ask id)`.
pub async fn seed(pool: &PgPool, qty: i64, key: &str) -> (i64, i64) {
    let mut c = pool.begin().await.unwrap();
    let le: i64 = sqlx::query_scalar(
        "INSERT INTO legal_entity (name, gstin) VALUES ('LKS', '24AAAAA0000A1Z5') RETURNING id",
    )
    .fetch_one(&mut *c)
    .await
    .unwrap();
    let party: i64 = sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) VALUES ('P1', 'Party 1', $1) RETURNING id",
    )
    .bind(le)
    .fetch_one(&mut *c)
    .await
    .unwrap();
    let silver: i64 = sqlx::query_scalar("SELECT id FROM commodity WHERE code = 'silver'")
        .fetch_one(&mut *c)
        .await
        .unwrap();
    let trade: i64 = sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         tax_profile, price_state, serial, ref, source, trade_day) \
         VALUES ('sell', 'silver', 'OUTRIGHT', $1, $2, $3, '{}'::jsonb, 'OPEN_PRICED', 1, \
         'S-1', 'ui', DATE '2026-12-01') RETURNING id",
    )
    .bind(party)
    .bind(silver)
    .bind(qty)
    .fetch_one(&mut *c)
    .await
    .unwrap();
    let ask: i64 = sqlx::query_scalar(
        "INSERT INTO ask (q_no, kind, chat_jid, payload, state) \
         VALUES ('Q-001', 'carry_settle', 'jid', jsonb_build_object('trade_id', $1::text), 'OPEN') \
         RETURNING id",
    )
    .bind(trade.to_string())
    .fetch_one(&mut *c)
    .await
    .unwrap();
    sqlx::query(CLAIM_SEED_SQL)
        .bind(key)
        .execute(&mut *c)
        .await
        .unwrap();
    c.commit().await.unwrap();
    (trade, ask)
}

/// `(state, answer->>'pick')` of the ask.
pub async fn ask_row(pool: &PgPool, ask: i64) -> (String, Option<String>) {
    sqlx::query_as("SELECT state, answer->>'pick' FROM ask WHERE id = $1")
        .bind(ask)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// The `msg_claim` state of `key`.
pub async fn claim_state(pool: &PgPool, key: &str) -> String {
    sqlx::query_scalar("SELECT state FROM msg_claim WHERE key = $1")
        .bind(key)
        .fetch_one(pool)
        .await
        .unwrap()
}
