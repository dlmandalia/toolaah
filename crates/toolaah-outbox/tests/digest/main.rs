//! U1.48 M21 `digest` tests: the 21:00 IST digest pass against fakes and `toolaah-ports` mocks (AT-FR-65-a).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake and mock
// signatures trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_65;
mod errors;
mod port;

use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use serde_json::Value;
use toolaah_clock::{FakeClock, IstDate, UtcTime};
use toolaah_outbox::digest::{DayFigures, DigestSource, PassOutcome, Section, run_pass};
use toolaah_ports::{Db, Error, ErrorCode, Outbox, OutboxKind, Tx};
use toolaah_types::OutboxId;

pub const GROUP: &str = "lks-bullion@g.us";
pub const SECTION_KEYS: [&str; 8] = [
    "bookings",
    "fixes",
    "allocations",
    "dos",
    "holds",
    "awaiting_premium",
    "open_questions",
    "ui_edits",
];

const MICROS: i64 = 1_000_000;

/// 21:00:00 IST on 2026-11-28 (15:30 UTC), unix seconds.
pub const DUE_2026_11_28: i64 = 1_795_879_800;
/// 21:00:00 IST on 2026-11-29.
pub const DUE_2026_11_29: i64 = 1_795_966_200;
/// 21:00:00 IST on 2027-01-31.
pub const DUE_2027_01_31: i64 = 1_801_409_400;
/// 21:00:00 IST on 2027-02-01.
pub const DUE_2027_02_01: i64 = 1_801_495_800;
/// 21:00:00 IST on 2027-12-31.
pub const DUE_2027_12_31: i64 = 1_830_267_000;
/// 21:00:00 IST on 2028-01-01.
pub const DUE_2028_01_01: i64 = 1_830_353_400;
/// 21:00:00 IST on 2028-02-28.
pub const DUE_2028_02_28: i64 = 1_835_364_600;
/// 21:00:00 IST on 2028-02-29.
pub const DUE_2028_02_29: i64 = 1_835_451_000;
/// 21:00:00 IST on 2028-03-01.
pub const DUE_2028_03_01: i64 = 1_835_537_400;

/// Unix seconds to `UtcTime`.
pub fn at(secs: i64) -> UtcTime {
    UtcTime::from_unix_micros(secs * MICROS)
}

pub fn date(year: i32, month: u8, day: u8) -> IstDate {
    IstDate { year, month, day }
}

/// Runs a future that never waits; fake and mock futures are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// Which fake step fails, and with what code.
#[derive(Clone, Copy, Default)]
pub struct Fail {
    pub tx: Option<ErrorCode>,
    pub queued: Option<ErrorCode>,
    pub figures: Option<ErrorCode>,
    pub enqueue: Option<ErrorCode>,
    pub commit: Option<ErrorCode>,
}

#[derive(Default)]
pub struct State {
    pub fail: Fail,
    pub figures: DayFigures,
    pub tx_opened: u32,
    pub commits: u32,
    pub enqueue_calls: u32,
    /// Rows enqueued in the open txn, not yet committed.
    pub pending: Vec<(OutboxKind, String)>,
    /// Rows whose txn committed: the successful enqueues.
    pub committed: Vec<(OutboxKind, String)>,
    pub queued_checks: Vec<IstDate>,
    pub figure_calls: Vec<(IstDate, UtcTime)>,
}

/// Shared recording fakes for `Db`, `Tx`, `Outbox` and `DigestSource`.
#[derive(Clone, Default)]
pub struct Fakes(Arc<Mutex<State>>);

impl Fakes {
    pub fn new() -> Fakes {
        Fakes::default()
    }

    pub fn failing(fail: Fail) -> Fakes {
        let f = Fakes::default();
        f.state().fail = fail;
        f
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs one pass with these fakes and the LKS Bullion group.
    pub fn pass(&self, clock: &FakeClock) -> Result<PassOutcome, Error> {
        block_on(run_pass(clock, self, self, self, GROUP))
    }

    /// Committed payloads as JSON.
    pub fn committed_json(&self) -> Vec<Value> {
        self.state()
            .committed
            .iter()
            .map(|(_, p)| serde_json::from_str(p).unwrap_or(Value::Null))
            .collect()
    }
}

fn fail_with(code: Option<ErrorCode>, what: &'static str) -> Result<(), Error> {
    match code {
        Some(c) => Err(Error::new(c, what)),
        None => Ok(()),
    }
}

pub struct FakeTx(Fakes);

impl Drop for FakeTx {
    fn drop(&mut self) {
        // Dropping without commit rolls back.
        self.0.state().pending.clear();
    }
}

#[async_trait]
impl Tx for FakeTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        let mut s = self.0.state();
        s.commits += 1;
        fail_with(s.fail.commit, "commit failed")?;
        let rows = std::mem::take(&mut s.pending);
        s.committed.extend(rows);
        Ok(())
    }
}

#[async_trait]
impl Db for Fakes {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        let fail = {
            let mut s = self.state();
            s.tx_opened += 1;
            s.fail.tx
        };
        fail_with(fail, "tx failed")?;
        Ok(Box::new(FakeTx(self.clone())))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

#[async_trait]
impl Outbox for Fakes {
    async fn enqueue(
        &self,
        _tx: &mut Box<dyn Tx>,
        kind: OutboxKind,
        payload: String,
    ) -> Result<OutboxId, Error> {
        let mut s = self.state();
        s.enqueue_calls += 1;
        fail_with(s.fail.enqueue, "enqueue failed")?;
        s.pending.push((kind, payload));
        let id = i64::try_from(s.committed.len() + s.pending.len()).unwrap_or(i64::MAX);
        Ok(OutboxId::new(id))
    }
}

#[async_trait]
impl DigestSource for Fakes {
    async fn digest_queued(&self, _tx: &mut Box<dyn Tx>, date: IstDate) -> Result<bool, Error> {
        let mut s = self.state();
        s.queued_checks.push(date);
        fail_with(s.fail.queued, "digest_queued failed")?;
        let want = Value::String(format!(
            "{:04}-{:02}-{:02}",
            date.year, date.month, date.day
        ));
        Ok(s.committed.iter().any(|(kind, p)| {
            *kind == OutboxKind::Digest
                && serde_json::from_str::<Value>(p)
                    .map(|v| v["date"] == want)
                    .unwrap_or(false)
        }))
    }

    async fn day_figures(
        &self,
        _tx: &mut Box<dyn Tx>,
        date: IstDate,
        as_of: UtcTime,
    ) -> Result<DayFigures, Error> {
        let mut s = self.state();
        s.figure_calls.push((date, as_of));
        fail_with(s.fail.figures, "day_figures failed")?;
        Ok(s.figures.clone())
    }
}

pub fn section(count: u32, refs: &[&str]) -> Section {
    Section {
        count,
        refs: refs.iter().map(|r| (*r).to_owned()).collect(),
    }
}
