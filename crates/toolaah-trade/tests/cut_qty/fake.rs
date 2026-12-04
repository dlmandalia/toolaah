//! In-memory `CutStore` that records every call, a stub `Tx` and a std-only
//! `block_on` for the cut_qty tests.

use std::future::Future;
use std::pin::pin;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_ports::{Error, ErrorCode, Tx};
use toolaah_trade::cut_qty::{AllocRow, AllocState, CutSnapshot, CutStore};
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

/// Quantity in whole booked units (kg / g).
pub fn kg(n: i64) -> Qty {
    Qty::from_e4(n * 10_000)
}

pub const TRADE: TradeId = TradeId::new(7);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    Lock {
        trade: TradeId,
    },
    Reverse {
        ids: Vec<AllocationId>,
    },
    SetQty {
        trade: TradeId,
        expected: Version,
        qty: Qty,
    },
}

/// Error the fake returns for an injected failure.
pub const INJECTED: ErrorCode = ErrorCode::RetryExhausted;

struct State {
    exists: bool,
    qty: Qty,
    version: Version,
    rows: Vec<AllocRow>,
    calls: Vec<Call>,
    /// `reverse_allocations` reports this many fewer rows than it updated.
    short_reverse: u64,
    /// `set_trade_qty` sees a newer version than expected.
    stale: bool,
    fail_lock: bool,
}

pub struct FakeStore {
    state: Mutex<State>,
}

impl FakeStore {
    /// A trade of `qty` at `version` with `rows` (ascending id).
    pub fn new(qty: Qty, version: i32, rows: &[(i64, AllocState, Qty)]) -> FakeStore {
        FakeStore {
            state: Mutex::new(State {
                exists: true,
                qty,
                version: Version::new(version),
                rows: rows
                    .iter()
                    .map(|&(id, state, weight)| AllocRow {
                        id: AllocationId::new(id),
                        state,
                        weight,
                    })
                    .collect(),
                calls: Vec::new(),
                short_reverse: 0,
                stale: false,
                fail_lock: false,
            }),
        }
    }

    pub fn missing() -> FakeStore {
        let store = FakeStore::new(kg(0), 1, &[]);
        store.state.lock().unwrap().exists = false;
        store
    }

    pub fn set_short_reverse(&self, n: u64) {
        self.state.lock().unwrap().short_reverse = n;
    }

    pub fn set_stale(&self) {
        self.state.lock().unwrap().stale = true;
    }

    pub fn set_fail_lock(&self) {
        self.state.lock().unwrap().fail_lock = true;
    }

    pub fn calls(&self) -> Vec<Call> {
        self.state.lock().unwrap().calls.clone()
    }

    pub fn reverses(&self) -> usize {
        self.calls()
            .iter()
            .filter(|c| matches!(c, Call::Reverse { .. }))
            .count()
    }

    pub fn set_qtys(&self) -> usize {
        self.calls()
            .iter()
            .filter(|c| matches!(c, Call::SetQty { .. }))
            .count()
    }

    pub fn writes(&self) -> usize {
        self.reverses() + self.set_qtys()
    }

    pub fn qty(&self) -> Qty {
        self.state.lock().unwrap().qty
    }

    pub fn version(&self) -> Version {
        self.state.lock().unwrap().version
    }

    pub fn rows(&self) -> Vec<AllocRow> {
        self.state.lock().unwrap().rows.clone()
    }
}

fn delivered(state: AllocState) -> bool {
    matches!(state, AllocState::Released | AllocState::Received)
}

fn reversible(state: AllocState) -> bool {
    matches!(
        state,
        AllocState::Preview | AllocState::Committed | AllocState::Billed
    )
}

impl CutStore for FakeStore {
    async fn lock_allocations(
        &self,
        _tx: &mut Box<dyn Tx>,
        trade: TradeId,
    ) -> Result<CutSnapshot, Error> {
        let mut st = self.state.lock().unwrap();
        st.calls.push(Call::Lock { trade });
        if st.fail_lock {
            return Err(Error::new(INJECTED, "injected lock failure"));
        }
        if !st.exists || trade != TRADE {
            return Err(Error::new(ErrorCode::NotFound, "no trade"));
        }
        let live: Vec<&AllocRow> = st.rows.iter().filter(|r| delivered(r.state)).collect();
        Ok(CutSnapshot {
            qty: st.qty,
            version: st.version,
            delivered_qty: Qty::from_e4(live.iter().map(|r| r.weight.e4()).sum()),
            delivered_peti: live.len() as i64,
            rows: st.rows.clone(),
        })
    }

    async fn reverse_allocations(
        &self,
        _tx: &mut Box<dyn Tx>,
        ids: &[AllocationId],
    ) -> Result<u64, Error> {
        let mut st = self.state.lock().unwrap();
        st.calls.push(Call::Reverse { ids: ids.to_vec() });
        let mut n = 0;
        for row in st.rows.iter_mut() {
            if ids.contains(&row.id) && reversible(row.state) {
                row.state = AllocState::Reversed;
                n += 1;
            }
        }
        Ok(n - st.short_reverse.min(n))
    }

    async fn set_trade_qty(
        &self,
        _tx: &mut Box<dyn Tx>,
        trade: TradeId,
        expected: Version,
        qty: Qty,
    ) -> Result<Version, Error> {
        let mut st = self.state.lock().unwrap();
        st.calls.push(Call::SetQty {
            trade,
            expected,
            qty,
        });
        if st.stale || expected != st.version {
            return Err(Error::new(ErrorCode::VersionStale, "trade version moved"));
        }
        st.qty = qty;
        st.version = Version::new(st.version.get() + 1);
        Ok(st.version)
    }
}
