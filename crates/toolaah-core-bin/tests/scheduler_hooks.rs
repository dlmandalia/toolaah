//! CR-145 (D-625): the scheduler jobs `Jobs::from_state` builds. `reminders` is a
//! `PremiumReminder` on CR-137's `PgAwaitingPremium` (reads pool) when the state has a `PgDb` and
//! the `Settings` and `Outbox` slots, else `None`; `digest` and `asset_gc` stay `None`; `recon` is
//! the `Recon` slot. The reminders loop runs at start, every 30 min, once after a long jump and on
//! after a failed pass. The live case (`full_db`, `SKIP db` without a test database) runs the
//! wired job twice on one trade awaiting premium: one `reminder` row, then none more.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); mock closures return it.
#![allow(clippy::result_large_err)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use common::*;
use toolaah_clock::FakeClock;
use toolaah_core_bin::state::{AppState, Mode, StateBuilder};
use toolaah_core_bin::workers::scheduler::{self, Jobs};
use toolaah_outbox::scheduler::{AwaitingPremium, AwaitingTrade, PremiumReminder};
use toolaah_ports::*;

/// A state on `MockDb` (no `PgDb`) after `f` sets its slots.
fn mock_state(clock: Arc<FakeClock>, f: impl FnOnce(&mut StateBuilder)) -> AppState {
    let mut b = StateBuilder::new(clock, Arc::new(MockDb::new()), Arc::new(FakeMon::healthy()));
    f(&mut b);
    b.build(Mode::Test).unwrap()
}

#[cfg(feature = "postgres")]
mod lazy {
    use toolaah_db::db::{DbConfig, PgDb};

    use super::*;

    /// A state on a lazy `PgDb` at an unreachable URL (no I/O), with `Settings` and `Outbox` set
    /// as `settings` and `outbox` say.
    pub fn pg_state(settings: bool, outbox: bool) -> (AppState, Arc<PgDb>) {
        let clock = clock();
        let pg = Arc::new(
            PgDb::new(
                DbConfig::new("postgres://toolaah_app@127.0.0.1:1/none"),
                clock.clone(),
            )
            .unwrap(),
        );
        let mut b = StateBuilder::new(clock, pg.clone(), Arc::new(FakeMon::healthy()));
        b.set_pg(pg.clone());
        if settings {
            b.set_settings(Arc::new(MapSettings::issuer("1")));
        }
        if outbox {
            b.set_outbox(Arc::new(MockOutbox::new()));
        }
        (b.build(Mode::Test).unwrap(), pg)
    }
}

// ------------------------------------------------------------------ 7a / 7b

/// 7a: with a `PgDb`, `Settings` and `Outbox`, `reminders` is set, and building it opens nothing.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn reminders_set_with_pg_db() {
    let (s, pg) = lazy::pg_state(true, true);
    let jobs = Jobs::from_state(&s);
    assert!(
        jobs.reminders.is_some(),
        "reminders: PremiumReminder on PgAwaitingPremium (CR-145)"
    );
    assert_eq!(pg.reads().size(), 0, "no reads connection at build time");
    assert_eq!(pg.writes().size(), 0, "no writes connection at build time");
}

/// 7b: no `PgDb` (`MockDb` state), even with `Settings` and `Outbox` set: `reminders` is `None`.
#[tokio::test]
async fn reminders_none_without_pg_db() {
    assert!(Jobs::from_state(&test_state(clock())).reminders.is_none());
    let s = mock_state(clock(), |b| {
        b.set_settings(Arc::new(MapSettings::issuer("1")));
        b.set_outbox(Arc::new(MockOutbox::new()));
    });
    assert!(Jobs::from_state(&s).reminders.is_none(), "no PgDb: None");
}

/// 7b: a `PgDb` without the `Settings` or the `Outbox` slot: `reminders` is `None`.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn reminders_none_without_settings_or_outbox() {
    let (s, _) = lazy::pg_state(false, true);
    assert!(
        Jobs::from_state(&s).reminders.is_none(),
        "no Settings: None"
    );
    let (s, _) = lazy::pg_state(true, false);
    assert!(Jobs::from_state(&s).reminders.is_none(), "no Outbox: None");
}

// ------------------------------------------------------------------ 7c

/// 7c: `digest` and `asset_gc` stay `None` without a `PgDb`.
#[tokio::test]
async fn digest_and_asset_gc_none_without_pg_db() {
    let jobs = Jobs::from_state(&test_state(clock()));
    assert!(jobs.digest.is_none(), "digest: no Postgres DigestSource");
    assert!(jobs.asset_gc.is_none(), "asset gc: no owner (A10)");
}

/// 7c: `digest` and `asset_gc` stay `None` with a `PgDb`.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn digest_and_asset_gc_none_with_pg_db() {
    let (s, _) = lazy::pg_state(true, true);
    let jobs = Jobs::from_state(&s);
    assert!(jobs.digest.is_none(), "digest: no Postgres DigestSource");
    assert!(jobs.asset_gc.is_none(), "asset gc: no owner (A10)");
}

// ------------------------------------------------------------------ 7d

/// 7d: `recon` is set exactly when the `Recon` slot is, and runs once at 23:30 IST.
#[tokio::test]
async fn recon_slot_runs_at_2330_ist() {
    assert!(Jobs::from_state(&test_state(clock())).recon.is_none());
    // START is 2027-01-15 08:00 UTC = 13:30 IST; recon is due 23:30 IST, 10 h later.
    let clock = clock();
    let calls = Arc::new(AtomicU32::new(0));
    let s = {
        let n = calls.clone();
        mock_state(clock.clone(), move |b| {
            let mut r = MockRecon::new();
            r.expect_nightly().returning(move || {
                n.fetch_add(1, Ordering::SeqCst);
                Ok(Vec::new())
            });
            b.set_recon(Arc::new(r));
        })
    };
    let jobs = Jobs::from_state(&s);
    assert!(jobs.recon.is_some(), "recon: the Recon slot");
    let handle = scheduler::spawn_with(&s, s.shutdown(), jobs);
    settle().await;
    clock.advance(Duration::from_secs(10 * 3600 - 1));
    settle().await;
    assert_eq!(calls.load(Ordering::SeqCst), 0, "not before 23:30 IST");
    clock.advance(Duration::from_secs(1));
    settle().await;
    assert_eq!(calls.load(Ordering::SeqCst), 1, "once at 23:30 IST");
    s.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .unwrap()
        .unwrap();
}

// ------------------------------------------------------------------ 7e

/// `AwaitingPremium` that counts `list` calls, lists nothing and fails while `fail` is set.
#[derive(Default)]
struct CountSource {
    calls: AtomicU32,
    fail: AtomicBool,
}

#[async_trait]
impl AwaitingPremium for CountSource {
    async fn list(&self, _tx: &mut Box<dyn Tx>) -> Result<Vec<AwaitingTrade>, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail.load(Ordering::SeqCst) {
            return Err(Error::new(ErrorCode::Internal, "source down"));
        }
        Ok(Vec::new())
    }
}

/// A `MockDb` whose txns commit.
fn committing_db() -> MockDb {
    let mut db = MockDb::new();
    db.expect_tx().returning(|| {
        let mut tx = MockTx::new();
        tx.expect_commit().returning(|| Ok(()));
        Ok(Box::new(tx) as Box<dyn Tx>)
    });
    db
}

/// 7e: a reminders job runs at start, again after 30 min (not before), once after a multi-day
/// jump, and the pass after a failed one still runs.
#[tokio::test]
async fn reminders_loop_every_30_min_no_burst() {
    let clock = clock();
    let source = Arc::new(CountSource::default());
    let reminder = PremiumReminder::new(
        Arc::new(committing_db()),
        Arc::new(MapSettings::issuer("1")),
        Arc::new(MockOutbox::new()),
        clock.clone(),
        source.clone(),
    );
    let s = test_state(clock.clone());
    let mut jobs = Jobs::from_state(&s);
    jobs.reminders = Some(Arc::new(reminder));
    let handle = scheduler::spawn_with(&s, s.shutdown(), jobs);
    let calls = || source.calls.load(Ordering::SeqCst);

    settle().await;
    assert_eq!(calls(), 1, "a pass at start");
    clock.advance(Duration::from_secs(30 * 60 - 1));
    settle().await;
    assert_eq!(calls(), 1, "not before 30 min");
    clock.advance(Duration::from_secs(1));
    settle().await;
    assert_eq!(calls(), 2, "again at 30 min");

    clock.advance(Duration::from_secs(3 * 86_400));
    settle().await;
    assert_eq!(calls(), 3, "one pass after a 3-day jump, no burst");

    source.fail.store(true, Ordering::SeqCst);
    clock.advance(scheduler::REMINDER_EVERY);
    settle().await;
    assert_eq!(calls(), 4, "the failing pass ran");
    source.fail.store(false, Ordering::SeqCst);
    clock.advance(scheduler::REMINDER_EVERY);
    settle().await;
    assert_eq!(calls(), 5, "the pass after a failed one still runs");

    s.trigger_shutdown();
    tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .unwrap()
        .unwrap();
}

// ------------------------------------------------------------------ 7f

/// `Db` port over the `PgDb` writes pool with no quorum pre-check: the test database has no `vps`
/// standby, so `PgDb::tx` answers `QUORUM_LOST` there (evidence/CR-145/defects.md row 6).
#[cfg(feature = "postgres")]
struct PoolDb(sqlx::PgPool);

/// `Tx` port over one sqlx txn; dropping it without `commit` rolls back.
#[cfg(feature = "postgres")]
struct PoolTx(sqlx::Transaction<'static, sqlx::Postgres>);

#[cfg(feature = "postgres")]
fn db_err(e: sqlx::Error) -> Error {
    Error::new(ErrorCode::Internal, format!("test db: {e}"))
}

#[cfg(feature = "postgres")]
fn bind<'q>(
    mut q: sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments>,
    params: &[Param],
) -> sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments> {
    for p in params {
        q = match p {
            Param::I64(v) => q.bind(*v),
            Param::Text(v) => q.bind(v.to_string()),
            Param::Bool(v) => q.bind(*v),
        };
    }
    q
}

#[cfg(feature = "postgres")]
#[async_trait]
impl Db for PoolDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        Ok(Box::new(PoolTx(self.0.begin().await.map_err(db_err)?)))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

#[cfg(feature = "postgres")]
#[async_trait]
impl Tx for PoolTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.0.commit().await.map_err(db_err)
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        let done = bind(sqlx::query(sql), params)
            .execute(&mut *self.0)
            .await
            .map_err(db_err)?;
        Ok(done.rows_affected())
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        use sqlx::Row;
        let row = bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.0)
            .await
            .map_err(db_err)?;
        row.map(|r| r.try_get::<i64, _>(0).map_err(db_err))
            .transpose()
    }
}

/// 7f: on a live schema, the `reminders` job `from_state` builds (state with a real `PgDb`)
/// queues one `reminder` row for a trade waiting 31 min, and a second pass adds none.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn live_reminders_one_row_per_trade() {
    use toolaah_db::db::{DbConfig, PgDb};

    let Some(db) = full_db("cr145_rem").await else {
        return;
    };
    let clock = clock();
    let mut c = db.connect().await;
    let le: i64 =
        sqlx::query_scalar("INSERT INTO legal_entity (name, gstin) VALUES ($1, $2) RETURNING id")
            .bind("LKS")
            .bind("24AAAAA0000A1Z5")
            .fetch_one(&mut c)
            .await
            .unwrap();
    let party: i64 = sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind("P1")
    .bind("Party One")
    .bind(le)
    .fetch_one(&mut c)
    .await
    .unwrap();
    // Created 31 min before the fake clock's now: past the default 30 min delay.
    let created_at = START - 31 * 60 * 1_000_000;
    let trade: i64 = sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         premium_paise, mcx_paise, tax_profile, price_state, serial, ref, void, source, trade_day, \
         created_at) \
         VALUES ('buy', 'regular', 'UNFIXED_MCX_LATER', $1, \
         (SELECT id FROM commodity WHERE code = 'silver'), 300000, NULL, 7500000, '{}'::jsonb, \
         'OPEN_UNPRICED', 1, 'S-1', false, 'wa', DATE '2027-01-15', \
         to_timestamp(0) + $2 * interval '1 microsecond') RETURNING id",
    )
    .bind(party)
    .bind(created_at)
    .fetch_one(&mut c)
    .await
    .unwrap();

    let pg = Arc::new(PgDb::new(DbConfig::new(scoped_url(&db.schema)), clock.clone()).unwrap());
    let ports = dep_ports(&db, clock.clone(), MapSettings::issuer("1"));
    let db_port = Arc::new(PoolDb(pg.writes().clone()));
    let mut b = StateBuilder::new(clock, db_port, Arc::new(FakeMon::healthy()));
    b.set_pg(pg);
    b.set_settings(ports.settings);
    b.set_outbox(ports.outbox);
    let s = b.build(Mode::Test).unwrap();
    let job = Jobs::from_state(&s)
        .reminders
        .expect("reminders wired on a PgDb state");

    let count = "SELECT count(*) FROM outbox WHERE kind = 'reminder' \
                 AND payload -> 'trade_id' = to_jsonb($1::bigint)";
    let first = job.run_pass().await.unwrap();
    let rows: i64 = sqlx::query_scalar(count)
        .bind(trade)
        .fetch_one(&mut c)
        .await
        .unwrap();
    println!(
        "live db: first pass queued {}, reminder rows {rows}",
        first.queued
    );
    assert_eq!(
        (first.queued, rows),
        (1, 1),
        "one reminder row for the trade"
    );

    let second = job.run_pass().await.unwrap();
    let rows: i64 = sqlx::query_scalar(count)
        .bind(trade)
        .fetch_one(&mut c)
        .await
        .unwrap();
    let all: i64 = sqlx::query_scalar("SELECT count(*) FROM outbox WHERE kind = 'reminder'")
        .fetch_one(&mut c)
        .await
        .unwrap();
    println!(
        "live db: second pass queued {}, reminder rows {rows}",
        second.queued
    );
    assert_eq!((second.queued, rows, all), (0, 1, 1), "no second row");

    drop(c);
    db.drop_schema().await;
}
