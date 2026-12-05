//! Test-only port adapters: a `Tx`/`Db` over the test pool (binds `Param`, reads column 0 as
//! `i64`, like `toolaah-db/src/db/tx.rs`) and fakes for `Ledger`, `Asks`, `Clock` and `Settings`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use sqlx::postgres::PgArguments;
use sqlx::query::Query;
use sqlx::{PgPool, Postgres, Row, Transaction};
use toolaah_do::issue::DO_NUMBER_DEFAULT_FORMAT_KEY;
use toolaah_ports::{
    AskOpen, AskRef, Asks, Clock, Db, Error, ErrorCode, IstDate, Ledger, Mono, NewEvent, Param,
    Setting, Settings, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{AskId, EventSeq, Version};

fn db_err(_: sqlx::Error) -> Error {
    Error::new(ErrorCode::Internal, "test tx: db error")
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

/// `Tx` over one sqlx transaction; dropping it rolls back.
pub struct PgTestTx(Transaction<'static, Postgres>);

#[async_trait]
impl Tx for PgTestTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.0.commit().await.map_err(db_err)
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        bind(sqlx::query(sql), params)
            .execute(&mut *self.0)
            .await
            .map(|r| r.rows_affected())
            .map_err(db_err)
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        match bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.0)
            .await
            .map_err(db_err)?
        {
            Some(row) => row.try_get::<i64, _>(0).map(Some).map_err(db_err),
            None => Ok(None),
        }
    }
}

/// `Db` whose `tx()` begins a [`PgTestTx`] on the pool.
pub struct PgTestDb(pub PgPool);

#[async_trait]
impl Db for PgTestDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        let tx = self.0.begin().await.map_err(db_err)?;
        Ok(Box::new(PgTestTx(tx)))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// Begins one test txn directly, for the `ApproveStore` tests.
pub async fn begin(pool: &PgPool) -> Box<dyn Tx> {
    Box::new(PgTestTx(pool.begin().await.unwrap()))
}

/// Records every append.
#[derive(Default)]
pub struct FakeLedger {
    pub appends: Mutex<Vec<NewEvent>>,
}

#[async_trait]
impl Ledger for FakeLedger {
    async fn append(&self, _tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        let mut a = self.appends.lock().unwrap();
        a.push(event);
        Ok(EventSeq::new(a.len() as i64))
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        _event: NewEvent,
    ) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "reverse not used"))
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "verify_chain not used"))
    }
}

/// Asks are not used by `checks`, `pack` or `approve`.
pub struct FakeAsks;

#[async_trait]
impl Asks for FakeAsks {
    async fn open(&self, _ask: AskOpen) -> Result<AskRef, Error> {
        Ok(AskRef::new(AskId::new(1), "Q-001"))
    }

    async fn answer(&self, _ctx: &WriteCtx, _id: AskId, _answer: String) -> Result<(), Error> {
        Ok(())
    }
}

/// 2026-12-05 IST (FY 26-27).
pub struct FixedClock;

impl Clock for FixedClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(1_796_000_000_000_000)
    }

    fn today_ist(&self) -> IstDate {
        IstDate {
            year: 2026,
            month: 12,
            day: 5,
        }
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(std::time::Duration::ZERO)
    }

    // `toolaah_clock::Sleep` written out: this crate has no `toolaah-clock` dependency.
    fn sleep_until(
        &self,
        _deadline: Mono,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>> {
        Box::pin(async {})
    }
}

/// Serves fixed values; a missing key is `NOT_FOUND`.
pub struct FakeSettings(pub HashMap<String, String>);

impl FakeSettings {
    /// `default_issuer` = `issuer` (when given) and the default DO number format `{inv_no}`.
    pub fn new(issuer: Option<i64>) -> FakeSettings {
        let mut m = HashMap::new();
        m.insert(
            DO_NUMBER_DEFAULT_FORMAT_KEY.to_string(),
            "\"{inv_no}\"".to_string(),
        );
        if let Some(i) = issuer {
            m.insert("default_issuer".to_string(), i.to_string());
        }
        FakeSettings(m)
    }

    pub fn with(mut self, key: &str, value: &str) -> FakeSettings {
        self.0.insert(key.to_string(), value.to_string());
        self
    }
}

#[async_trait]
impl Settings for FakeSettings {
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
        Err(Error::new(ErrorCode::Internal, "set not used"))
    }
}

/// Settings and clock as the trait objects the stores take.
pub fn ports(settings: FakeSettings) -> (Arc<dyn Settings>, Arc<dyn Clock>) {
    (Arc::new(settings), Arc::new(FixedClock))
}
