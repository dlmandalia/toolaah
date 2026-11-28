//! U1.40 M18 `handover` tests: `Handover` against a mocked and a fake `HandoverStore` (AT-FR-79-a, AT-FR-80-a).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_79;
mod at_fr_80;
mod errors;
mod fake;
mod port;

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use mockall::mock;
use toolaah_delivery::handover::{HandoverRow, HandoverStore, Release};
use toolaah_ports::{Db, Error, ErrorCode, IstDate, Source, Tx, WriteCtx};
use toolaah_types::AllocationId;

mock! {
    pub Store {}

    #[async_trait]
    impl HandoverStore for Store {
        async fn lock(&self, tx: &mut Box<dyn Tx>, ids: &[AllocationId]) -> Result<Vec<HandoverRow>, Error>;
        async fn release(&self, tx: &mut Box<dyn Tx>, ctx: &WriteCtx, rows: &[Release]) -> Result<(), Error>;
    }
}

// The crate builds `toolaah-ports` without feature `mock`, so `Db` and `Tx` are mocked here.
mock! {
    pub Db {}

    #[async_trait]
    impl Db for Db {
        async fn tx(&self) -> Result<Box<dyn Tx>, Error>;
        async fn quorum_probe(&self) -> Result<(), Error>;
    }
}

mock! {
    pub Tx {}

    #[async_trait]
    impl Tx for Tx {
        async fn commit(self: Box<Self>) -> Result<(), Error>;
    }
}

/// Runs a future that never waits; mock and fake futures are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

pub const fn date(year: i32, month: u8, day: u8) -> IstDate {
    IstDate { year, month, day }
}

/// The DO / planned date already on the rows.
pub const DO_DATE: IstDate = date(2026, 11, 20);
/// The physical handover date.
pub const HANDOVER_DATE: IstDate = date(2026, 11, 24);

pub fn aid(id: i64) -> AllocationId {
    AllocationId::new(id)
}

pub fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

pub fn err(code: ErrorCode) -> Error {
    Error::new(code, "injected by test")
}

/// Asserts `res` failed with `code`.
pub fn assert_code(res: Result<(), Error>, code: ErrorCode) {
    match res {
        Ok(()) => panic!("expected {code}, got Ok"),
        Err(e) => assert_eq!(e.code, code, "{e:?}"),
    }
}
