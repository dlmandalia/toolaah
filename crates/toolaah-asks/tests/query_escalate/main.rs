//! U2.51 M20 `query_escalate` tests: the escalate txn over `MemEscalateStore` with hand-written
//! `Db`/`Tx`/`Clock` fakes (this crate has no `mock` feature) and the store's in-memory ledger
//! (04-lld/09-delta-v048-txn.md §4; 09-delta-v048-data.md §1-§2 T9).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod escalate;

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_asks::query_escalate::{Escalate, LockEntry, LockMode, MemEscalateStore};
use toolaah_ports::{Clock, Db, Error, IstDate, Mono, Tx, UtcTime};
use toolaah_types::AskId;

/// Fake clock time: 2026-11-27T00:00:00Z.
pub const T0: UtcTime = UtcTime::from_unix_micros(1_795_737_600_000_000);

/// F8 order of the tables the escalate txn locks.
pub const F8: [&str; 4] = ["ask", "banner", "outbox", "ledger_head"];

/// Runs a future that never waits; store and fake futures here are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

pub fn aid(id: i64) -> AskId {
    AskId::new(id)
}

/// A clock stopped at `T0`.
pub struct StopClock;

impl Clock for StopClock {
    fn now_utc(&self) -> UtcTime {
        T0
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(T0)
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    // `toolaah_clock::Sleep` spelled out: this crate reaches the clock only through `toolaah_ports`.
    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

/// The inner `Tx`: commit returns `result`.
pub struct FakeTx {
    pub result: Result<(), Error>,
}

#[async_trait]
impl Tx for FakeTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.result
    }
}

/// `Db` fake: txns are `store` txns; `tx` fails with `tx_err`, and the next commits fail with
/// the queued `commit_errs`.
pub struct FakeDb {
    store: Arc<MemEscalateStore>,
    tx_err: Mutex<Option<Error>>,
    commit_errs: Mutex<Vec<Error>>,
}

impl FakeDb {
    pub fn new(store: &Arc<MemEscalateStore>) -> FakeDb {
        FakeDb {
            store: Arc::clone(store),
            tx_err: Mutex::new(None),
            commit_errs: Mutex::new(Vec::new()),
        }
    }

    pub fn fail_tx(&self, err: Error) {
        *self.tx_err.lock().unwrap() = Some(err);
    }

    pub fn fail_next_commit(&self, err: Error) {
        self.commit_errs.lock().unwrap().push(err);
    }
}

#[async_trait]
impl Db for FakeDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        if let Some(err) = self.tx_err.lock().unwrap().take() {
            return Err(err);
        }
        let result = self.commit_errs.lock().unwrap().pop().map_or(Ok(()), Err);
        Ok(self.store.begin(Box::new(FakeTx { result })))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

pub struct Rig {
    pub store: Arc<MemEscalateStore>,
    pub db: Arc<FakeDb>,
    pub escalate: Escalate,
}

/// Store with ask 1 `OPEN`.
pub fn rig() -> Rig {
    let store = Arc::new(MemEscalateStore::new());
    store.seed_ask(aid(1), toolaah_asks::query_escalate::AskState::Open);
    let db = Arc::new(FakeDb::new(&store));
    let escalate = Escalate::new(
        db.clone(),
        store.clone(),
        store.ledger(),
        Arc::new(StopClock),
    );
    Rig {
        store,
        db,
        escalate,
    }
}

/// The log as `(table, mode, row)` tuples.
pub fn log_of(store: &MemEscalateStore) -> Vec<(&'static str, LockMode, String)> {
    store
        .lock_log()
        .into_iter()
        .map(|LockEntry { table, mode, row }| (table, mode, row))
        .collect()
}

/// Asserts the locks in `log` never go backwards in F8.
pub fn assert_f8(log: &[LockEntry]) {
    let slots: Vec<usize> = log
        .iter()
        .filter(|e| e.mode != LockMode::Read)
        .filter_map(|e| F8.iter().position(|t| *t == e.table))
        .collect();
    assert!(slots.is_sorted(), "F8 order broken: {log:?}");
}
