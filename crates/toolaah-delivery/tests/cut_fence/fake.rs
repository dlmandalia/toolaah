//! In-memory `FenceStore` that records every call, a stub `Tx` and a std-only
//! `block_on` for the cut_fence tests.

use std::future::Future;
use std::pin::pin;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_delivery::cut_fence::{AllocState, FenceRow, FenceSnapshot, FenceStore};
use toolaah_ports::{Error, ErrorCode, Tx};
use toolaah_types::{AllocationId, Qty, TradeId, Version};

/// Drives a future to completion; the fake store never returns `Pending`.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// `Tx` with nothing behind it.
pub struct StubTx;

#[async_trait]
impl Tx for StubTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        Ok(())
    }
}

pub fn stub_tx() -> Box<dyn Tx> {
    Box::new(StubTx)
}

pub const TRADE: TradeId = TradeId::new(7);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    LockTradeShare { trade: TradeId },
    LockAllocationsRecheck { trade: TradeId },
}

/// Error the fake returns for an injected failure.
pub const INJECTED: ErrorCode = ErrorCode::RetryExhausted;

struct State {
    exists: bool,
    qty: Qty,
    version: Version,
    rows: Vec<(FenceRow, Qty)>,
    calls: Vec<Call>,
    fail_share: bool,
}

pub struct FakeStore {
    state: Mutex<State>,
}

impl FakeStore {
    /// A trade of `qty` e4 at `version` with `rows` of (id, state, weight e4), ascending id.
    pub fn new(qty: i64, version: i32, rows: &[(i64, AllocState, i64)]) -> FakeStore {
        FakeStore {
            state: Mutex::new(State {
                exists: true,
                qty: Qty::from_e4(qty),
                version: Version::new(version),
                rows: rows
                    .iter()
                    .map(|&(id, state, weight)| {
                        (
                            FenceRow {
                                id: AllocationId::new(id),
                                state,
                            },
                            Qty::from_e4(weight),
                        )
                    })
                    .collect(),
                calls: Vec::new(),
                fail_share: false,
            }),
        }
    }

    pub fn missing() -> FakeStore {
        let store = FakeStore::new(0, 1, &[]);
        store.state.lock().unwrap().exists = false;
        store
    }

    pub fn set_fail_share(&self) {
        self.state.lock().unwrap().fail_share = true;
    }

    /// A concurrent writer (a committed cut) bumps the trade version.
    pub fn bump_version(&self) {
        let mut st = self.state.lock().unwrap();
        st.version = Version::new(st.version.get() + 1);
    }

    /// A concurrent writer moves row `id` to `state`.
    pub fn set_state(&self, id: i64, state: AllocState) {
        let mut st = self.state.lock().unwrap();
        for (row, _) in st.rows.iter_mut() {
            if row.id == AllocationId::new(id) {
                row.state = state;
            }
        }
    }

    pub fn remove_row(&self, id: i64) {
        let mut st = self.state.lock().unwrap();
        st.rows.retain(|(row, _)| row.id != AllocationId::new(id));
    }

    pub fn calls(&self) -> Vec<Call> {
        self.state.lock().unwrap().calls.clone()
    }

    /// The trade row's (qty, version).
    pub fn trade(&self) -> (Qty, Version) {
        let st = self.state.lock().unwrap();
        (st.qty, st.version)
    }
}

impl FenceStore for FakeStore {
    async fn lock_trade_share(&self, _tx: &mut Box<dyn Tx>, trade: TradeId) -> Result<(), Error> {
        let mut st = self.state.lock().unwrap();
        st.calls.push(Call::LockTradeShare { trade });
        if st.fail_share {
            return Err(Error::new(INJECTED, "injected share-lock failure"));
        }
        if !st.exists || trade != TRADE {
            return Err(Error::new(ErrorCode::NotFound, "no trade"));
        }
        Ok(())
    }

    async fn lock_allocations_recheck(
        &self,
        _tx: &mut Box<dyn Tx>,
        trade: TradeId,
    ) -> Result<FenceSnapshot, Error> {
        let mut st = self.state.lock().unwrap();
        st.calls.push(Call::LockAllocationsRecheck { trade });
        let delivered: Vec<Qty> = st
            .rows
            .iter()
            .filter(|(row, _)| matches!(row.state, AllocState::Released | AllocState::Received))
            .map(|&(_, weight)| weight)
            .collect();
        Ok(FenceSnapshot {
            version: st.version,
            delivered_peti: delivered.len() as i64,
            delivered_qty: Qty::from_e4(delivered.iter().map(|q| q.e4()).sum()),
            rows: st.rows.iter().map(|&(row, _)| row).collect(),
        })
    }
}
