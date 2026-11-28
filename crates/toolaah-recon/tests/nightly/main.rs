//! U1.43 M19 `nightly` tests: `Nightly` against a mocked or fake `NightlyStore` and a mocked
//! `Sheet` (AT-FR-81-a).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_81;
mod errors;
mod port;

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use mockall::mock;
use toolaah_ports::{Error, ReconFlag, ReconKind, WriteCtx};
use toolaah_recon::nightly::{ExcessFigures, ExcessKey, LotFigures, NightlyStore};
use toolaah_types::{CommodityId, LegalEntityId, Qty};

// mockall cannot mock an `async_trait` method that borrows a non-`self` argument (`Option<&str>`),
// so the mock holds owned-argument methods and the `NightlyStore` impl below forwards to them.
mock! {
    pub Store {
        pub fn lots_after(&self, after: Option<String>, limit: u32) -> Result<Vec<LotFigures>, Error>;
        pub fn excess_after(&self, after: Option<ExcessKey>, limit: u32) -> Result<Vec<ExcessFigures>, Error>;
    }
}

#[async_trait]
impl NightlyStore for MockStore {
    async fn lots_after(&self, after: Option<&str>, limit: u32) -> Result<Vec<LotFigures>, Error> {
        MockStore::lots_after(self, after.map(str::to_owned), limit)
    }

    async fn excess_after(
        &self,
        after: Option<ExcessKey>,
        limit: u32,
    ) -> Result<Vec<ExcessFigures>, Error> {
        MockStore::excess_after(self, after, limit)
    }
}

// toolaah-recon does not enable `toolaah-ports/mock`, so `toolaah_ports::MockSheet` is not built for
// this crate's tests; this is the same mock, declared locally.
mock! {
    pub Sheet {}

    #[async_trait]
    impl toolaah_ports::Sheet for Sheet {
        async fn mirror(&self, payload: String) -> Result<(), Error>;
        async fn import(&self, ctx: &WriteCtx) -> Result<(), Error>;
        async fn shadow_diff(&self) -> Result<u32, Error>;
        async fn rollback(&self, ctx: &WriteCtx) -> Result<(), Error>;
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

/// A Sheet mock whose write methods fail the test if called.
pub fn sheet_no_writes() -> MockSheet {
    let mut sheet = MockSheet::new();
    sheet.expect_mirror().never();
    sheet.expect_import().never();
    sheet.expect_rollback().never();
    sheet
}

/// A Sheet mock that answers `shadow_diff` once with `diff` and allows no writes.
pub fn sheet_diff(diff: Result<u32, Error>) -> Arc<MockSheet> {
    let mut sheet = sheet_no_writes();
    sheet
        .expect_shadow_diff()
        .times(1)
        .return_once(move || diff);
    Arc::new(sheet)
}

/// A good lot: `n` bars of 1 unit each, seq 1..n, matching the receipt.
pub fn good_lot(lot: &str, n: u32) -> LotFigures {
    let w = Qty::from_e4(i64::from(n) * 10_000);
    LotFigures {
        lot: lot.to_owned(),
        recorded_count: n,
        recorded_weight: w,
        bar_count: n,
        bar_weight: w,
        min_seq: if n == 0 { None } else { Some(1) },
        max_seq: if n == 0 {
            None
        } else {
            Some(i32::try_from(n).unwrap())
        },
    }
}

pub fn key(le: i64, c: i64) -> ExcessKey {
    ExcessKey {
        legal_entity_id: LegalEntityId::new(le),
        commodity_id: CommodityId::new(c),
    }
}

pub fn excess(le: i64, c: i64, ledger: i64, allocations: i64) -> ExcessFigures {
    ExcessFigures {
        legal_entity_id: LegalEntityId::new(le),
        commodity_id: CommodityId::new(c),
        ledger_balance: Qty::from_e4(ledger),
        from_allocations: Qty::from_e4(allocations),
    }
}

pub fn mismatch(detail: &str) -> ReconFlag {
    ReconFlag::new(ReconKind::Mismatch, detail)
}

/// Call counts of a `FakeStore`, kept by the test after the store moves into `Nightly`.
#[derive(Default)]
pub struct Calls {
    pub lots_after: AtomicU32,
    pub excess_after: AtomicU32,
}

impl Calls {
    pub fn lots(&self) -> u32 {
        self.lots_after.load(Ordering::SeqCst)
    }

    pub fn excess(&self) -> u32 {
        self.excess_after.load(Ordering::SeqCst)
    }
}

/// An in-memory store that pages per the `NightlyStore` contract and counts every call.
pub struct FakeStore {
    pub lots: Vec<LotFigures>,
    pub excess: Vec<ExcessFigures>,
    pub calls: Arc<Calls>,
}

impl FakeStore {
    pub fn new(lots: Vec<LotFigures>, excess: Vec<ExcessFigures>) -> (FakeStore, Arc<Calls>) {
        let calls = Arc::new(Calls::default());
        let store = FakeStore {
            lots,
            excess,
            calls: Arc::clone(&calls),
        };
        (store, calls)
    }
}

#[async_trait]
impl NightlyStore for FakeStore {
    async fn lots_after(&self, after: Option<&str>, limit: u32) -> Result<Vec<LotFigures>, Error> {
        self.calls.lots_after.fetch_add(1, Ordering::SeqCst);
        let mut rows: Vec<LotFigures> = self
            .lots
            .iter()
            .filter(|l| after.is_none_or(|a| l.lot.as_str() > a))
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.lot.as_bytes().cmp(b.lot.as_bytes()));
        rows.truncate(usize::try_from(limit).unwrap());
        Ok(rows)
    }

    async fn excess_after(
        &self,
        after: Option<ExcessKey>,
        limit: u32,
    ) -> Result<Vec<ExcessFigures>, Error> {
        self.calls.excess_after.fetch_add(1, Ordering::SeqCst);
        let key_of = |e: &ExcessFigures| ExcessKey {
            legal_entity_id: e.legal_entity_id,
            commodity_id: e.commodity_id,
        };
        let mut rows: Vec<ExcessFigures> = self
            .excess
            .iter()
            .filter(|e| after.is_none_or(|a| key_of(e) > a))
            .cloned()
            .collect();
        rows.sort_by_key(key_of);
        rows.truncate(usize::try_from(limit).unwrap());
        Ok(rows)
    }
}
