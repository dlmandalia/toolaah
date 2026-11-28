//! U1.36 M16 `approve` tests: `DoApprove` against hand-written fakes for the store, `Db`/`Tx`,
//! `Ledger`, `Asks` and `Clock` (AT-FR-5-a; 07-test-plan FR-5).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod any_member;
mod ask_errors;
mod at_fr_5_a;
mod errors;
mod port;
mod twice;

use std::collections::HashMap;
use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_do::approve::{ApproveStore, DoApprove, DoRow};
use toolaah_ports::{
    AskOpen, AskRef, Asks, Clock, Db, DocKind, DocState, Error, ErrorCode, IstDate, Ledger, Mono,
    NewEvent, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{AskId, DocId, EventSeq, Version};

/// Runs a future that never waits; every fake future is ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// Fixed time the fake clock reports.
pub const NOW: UtcTime = UtcTime::from_unix_micros(1_764_000_000_000_000);
pub const CHAT: &str = "120363000000000001@g.us";

/// Errors the fakes return instead of succeeding, one slot per call.
#[derive(Default)]
pub struct Fail {
    pub tx: Option<Error>,
    pub read: Option<Error>,
    pub mark: Option<Error>,
    pub append: Option<Error>,
    pub commit: Option<Error>,
    pub open: Option<Error>,
}

/// State shared by every fake: the ordered call log, the DO rows, appended events and opened asks.
#[derive(Default)]
pub struct World {
    pub log: Mutex<Vec<&'static str>>,
    pub rows: Mutex<HashMap<i64, DoRow>>,
    pub events: Mutex<Vec<NewEvent>>,
    pub opened: Mutex<Vec<AskOpen>>,
    pub fail: Mutex<Fail>,
}

impl World {
    /// A world holding `rows` as `(id, row)`.
    pub fn with(rows: &[(i64, DoRow)]) -> Arc<World> {
        let world = World::default();
        world.rows.lock().unwrap().extend(rows.iter().copied());
        Arc::new(world)
    }

    fn push(&self, op: &'static str) {
        self.log.lock().unwrap().push(op);
    }

    /// The calls made, in order.
    pub fn calls(&self) -> Vec<&'static str> {
        self.log.lock().unwrap().clone()
    }

    /// How many times `op` was called.
    pub fn count(&self, op: &str) -> usize {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|o| **o == op)
            .count()
    }

    pub fn row(&self, id: i64) -> DoRow {
        self.rows.lock().unwrap()[&id]
    }

    pub fn events(&self) -> Vec<NewEvent> {
        self.events.lock().unwrap().clone()
    }

    pub fn opened(&self) -> Vec<AskOpen> {
        self.opened.lock().unwrap().clone()
    }

    /// Sets a failure slot.
    pub fn fail(&self, f: impl FnOnce(&mut Fail)) {
        f(&mut self.fail.lock().unwrap());
    }

    /// Asserts nothing was written: no mark, no append, no commit.
    pub fn assert_zero_writes(&self) {
        assert_eq!(self.count("mark"), 0, "{:?}", self.calls());
        assert_eq!(self.count("append"), 0, "{:?}", self.calls());
        assert_eq!(self.count("commit"), 0, "{:?}", self.calls());
    }
}

/// A DO row in `state` at `version`, current version `ver`.
pub fn row(kind: DocKind, state: DocState, ver: i32, version: i32) -> DoRow {
    DoRow {
        kind,
        state,
        current_ver: ver,
        version: Version::new(version),
    }
}

pub fn draft(ver: i32, version: i32) -> DoRow {
    row(DocKind::Do, DocState::Draft, ver, version)
}

pub struct FakeStore(pub Arc<World>);

impl ApproveStore for FakeStore {
    async fn lock_and_read(
        &self,
        _tx: &mut Box<dyn Tx>,
        id: DocId,
    ) -> Result<Option<DoRow>, Error> {
        self.0.push("read");
        if let Some(e) = self.0.fail.lock().unwrap().read.take() {
            return Err(e);
        }
        Ok(self.0.rows.lock().unwrap().get(&id.get()).copied())
    }

    async fn mark_issued(
        &self,
        _tx: &mut Box<dyn Tx>,
        id: DocId,
        expected: Version,
    ) -> Result<Version, Error> {
        self.0.push("mark");
        if let Some(e) = self.0.fail.lock().unwrap().mark.take() {
            return Err(e);
        }
        let mut rows = self.0.rows.lock().unwrap();
        let row = rows.get_mut(&id.get()).unwrap();
        assert_eq!(row.version, expected, "mark_issued got a stale version");
        assert_eq!(row.state, DocState::Draft, "mark_issued on a non-draft");
        row.state = DocState::Issued;
        row.version = row.version.next().unwrap();
        Ok(row.version)
    }
}

pub struct FakeTx(Arc<World>);

#[async_trait]
impl Tx for FakeTx {
    /// Logs `commit` when it succeeds and `commit_failed` when it fails, so `count("commit")` is the
    /// number of commits that landed.
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        match self.0.fail.lock().unwrap().commit.take() {
            Some(e) => {
                self.0.push("commit_failed");
                Err(e)
            }
            None => {
                self.0.push("commit");
                Ok(())
            }
        }
    }
}

pub struct FakeDb(pub Arc<World>);

#[async_trait]
impl Db for FakeDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        self.0.push("tx");
        match self.0.fail.lock().unwrap().tx.take() {
            Some(e) => Err(e),
            None => Ok(Box::new(FakeTx(Arc::clone(&self.0)))),
        }
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        unreachable!("approve never probes the quorum")
    }
}

pub struct FakeLedger(pub Arc<World>);

#[async_trait]
impl Ledger for FakeLedger {
    async fn append(&self, _tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        self.0.push("append");
        if let Some(e) = self.0.fail.lock().unwrap().append.take() {
            return Err(e);
        }
        let mut events = self.0.events.lock().unwrap();
        events.push(event);
        Ok(EventSeq::new(events.len() as i64))
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        _event: NewEvent,
    ) -> Result<EventSeq, Error> {
        unreachable!("approve never reverses")
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        unreachable!("approve never verifies the chain")
    }
}

pub struct FakeAsks(pub Arc<World>);

#[async_trait]
impl Asks for FakeAsks {
    async fn open(&self, ask: AskOpen) -> Result<AskRef, Error> {
        self.0.push("open");
        if let Some(e) = self.0.fail.lock().unwrap().open.take() {
            return Err(e);
        }
        let mut opened = self.0.opened.lock().unwrap();
        opened.push(ask);
        let n = opened.len();
        Ok(AskRef::new(AskId::new(n as i64), format!("Q-{n:03}")))
    }

    async fn answer(&self, _ctx: &WriteCtx, _id: AskId, _answer: String) -> Result<(), Error> {
        unreachable!("approve never answers an ask")
    }
}

pub struct FakeClock;

impl Clock for FakeClock {
    fn now_utc(&self) -> UtcTime {
        NOW
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(NOW)
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        unreachable!("approve never sleeps")
    }
}

/// `DoApprove` wired to fakes over `world`.
pub fn svc(world: &Arc<World>) -> DoApprove<FakeStore> {
    DoApprove::new(
        FakeStore(Arc::clone(world)),
        Arc::new(FakeDb(Arc::clone(world))),
        Arc::new(FakeLedger(Arc::clone(world))),
        Arc::new(FakeAsks(Arc::clone(world))),
        Arc::new(FakeClock),
    )
}

/// Asserts `res` failed with `code`.
pub fn assert_code<T: std::fmt::Debug>(res: Result<T, Error>, code: ErrorCode) -> Error {
    let err = res.unwrap_err();
    assert_eq!(err.code, code, "{err:?}");
    err
}
