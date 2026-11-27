//! U1.42 M19 `eod` tests: `Eod` against a fake `UploadReader` and a fake or mocked `DayStore`
//! (AT-FR-28-a, GC-06).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the fake and mock
// signatures trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_28;
mod errors;
mod port;

use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use mockall::mock;
use toolaah_ports::{Error, IstDate, ReconFlag, ReconKind, Source, WriteCtx};
use toolaah_recon::eod::{DayStore, DocKind, Eod, EodRow, EodUpload, UploadReader};
use toolaah_types::{Money, Qty};

mock! {
    pub Store {}

    #[async_trait]
    impl DayStore for Store {
        async fn day_rows(&self, day: IstDate) -> Result<Vec<EodRow>, Error>;
    }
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

/// The trade day every test checks.
pub const DAY: IstDate = IstDate {
    year: 2026,
    month: 11,
    day: 27,
};

/// A reader that returns a fixed upload or error and counts its calls.
pub struct FakeReader {
    out: Result<EodUpload, Error>,
    calls: Arc<AtomicUsize>,
}

impl FakeReader {
    /// A reader returning `out`, and the counter of its calls.
    pub fn new(out: Result<EodUpload, Error>) -> (FakeReader, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let reader = FakeReader {
            out,
            calls: Arc::clone(&calls),
        };
        (reader, calls)
    }

    /// A reader returning `rows` for `DAY`.
    pub fn rows(rows: Vec<EodRow>) -> (FakeReader, Arc<AtomicUsize>) {
        FakeReader::new(Ok(EodUpload { day: DAY, rows }))
    }
}

impl UploadReader for FakeReader {
    fn read(&self, _file: &[u8]) -> Result<EodUpload, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.out.clone()
    }
}

/// A store holding rows per day; it records each day asked for and has no write path.
#[derive(Clone, Default)]
pub struct FakeStore {
    pub rows: Arc<Mutex<HashMap<IstDate, Vec<EodRow>>>>,
    pub asked: Arc<Mutex<Vec<IstDate>>>,
}

impl FakeStore {
    /// A store holding `rows` for `DAY`.
    pub fn day(rows: Vec<EodRow>) -> FakeStore {
        let store = FakeStore::default();
        store.rows.lock().unwrap().insert(DAY, rows);
        store
    }

    /// A copy of everything the store holds, to check that nothing was written.
    pub fn snapshot(&self) -> HashMap<IstDate, Vec<EodRow>> {
        self.rows.lock().unwrap().clone()
    }

    /// The days `day_rows` was asked for, in call order.
    pub fn asked(&self) -> Vec<IstDate> {
        self.asked.lock().unwrap().clone()
    }
}

#[async_trait]
impl DayStore for FakeStore {
    async fn day_rows(&self, day: IstDate) -> Result<Vec<EodRow>, Error> {
        self.asked.lock().unwrap().push(day);
        Ok(self
            .rows
            .lock()
            .unwrap()
            .get(&day)
            .cloned()
            .unwrap_or_default())
    }
}

/// The write context passed to every call; `eod` does not read it.
pub fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

/// A non-empty upload file; the fake reader ignores its bytes.
pub fn file() -> Vec<u8> {
    b"eod".to_vec()
}

/// A document dated `DAY` with qty 1.0000.
pub fn row(kind: DocKind, number: &str, party: &str, lines: &[i64], total: i64) -> EodRow {
    EodRow {
        kind,
        number: number.to_string(),
        party: party.to_string(),
        qty: Qty::from_e4(10_000),
        date: DAY,
        lines: lines.iter().copied().map(Money::from_paise).collect(),
        total: Money::from_paise(total),
    }
}

/// An invoice row.
pub fn inv(number: &str, party: &str, lines: &[i64], total: i64) -> EodRow {
    row(DocKind::Invoice, number, party, lines, total)
}

/// A DO row.
pub fn dor(number: &str, party: &str, lines: &[i64], total: i64) -> EodRow {
    row(DocKind::Do, number, party, lines, total)
}

/// Runs `eod` with the fake reader over `upload` and the fake store over `db`.
pub fn run(upload: Vec<EodRow>, db: Vec<EodRow>) -> Result<Vec<ReconFlag>, Error> {
    let (reader, _) = FakeReader::rows(upload);
    let eod = Eod::new(reader, FakeStore::day(db));
    block_on(eod.eod(&ctx(), file()))
}

/// Shorthand for an expected flag.
pub fn flag(kind: ReconKind, detail: &str) -> ReconFlag {
    ReconFlag::new(kind, detail)
}
