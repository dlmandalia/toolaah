//! Hand fakes for Path B: an in-memory `PathBStore`, a `Tx` that commits staged rows, and a fixed clock.

use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_alloc::path_b::{OpenTrade, PathBStore, StockBar};
use toolaah_ports::{Clock, Error, ErrorCode, IstDate, Mono, PlanLine, Tx, UtcTime};
use toolaah_types::{AllocationId, BarId, CommodityId, PartyId};

/// One allocation row the fake stored (sql/0003 `allocation`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedRow {
    pub id: AllocationId,
    pub line: PlanLine,
    pub delivery_date: IstDate,
}

#[derive(Default)]
pub struct State {
    /// `(bar_no, bar)` stock rows.
    pub bars: Vec<(String, StockBar)>,
    /// `(party, commodity, trade)` open sell trades.
    pub trades: Vec<(PartyId, CommodityId, OpenTrade)>,
    /// Rows written in the open transaction.
    pub staged: Vec<SavedRow>,
    /// Rows of committed transactions.
    pub saved: Vec<SavedRow>,
    /// Bars with a live allocation from a save (the unique index).
    pub live: BTreeSet<BarId>,
    /// Number of commits.
    pub commits: u32,
    /// Bar another writer takes between check and save.
    pub take_before_save: Option<BarId>,
    /// Error `bars_by_no` returns.
    pub bars_err: Option<Error>,
    /// Error `open_sell_trades` returns.
    pub trades_err: Option<Error>,
    pub next_id: i64,
}

pub fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Default)]
pub struct FakeStore {
    pub state: Arc<Mutex<State>>,
}

impl FakeStore {
    pub fn add_bar(&self, bar_no: &str, bar: StockBar) {
        lock(&self.state).bars.push((bar_no.to_owned(), bar));
    }

    pub fn add_trade(&self, party: PartyId, commodity: CommodityId, trade: OpenTrade) {
        lock(&self.state).trades.push((party, commodity, trade));
    }

    pub fn saved(&self) -> Vec<SavedRow> {
        lock(&self.state).saved.clone()
    }

    pub fn commits(&self) -> u32 {
        lock(&self.state).commits
    }

    /// A transaction handle bound to this store.
    pub fn tx(&self, commit_err: Option<Error>) -> Box<dyn Tx> {
        Box::new(FakeTx {
            state: self.state.clone(),
            commit_err,
        })
    }
}

impl PathBStore for FakeStore {
    async fn bars_by_no(&self, bar_no: &str) -> Result<Vec<StockBar>, Error> {
        let st = lock(&self.state);
        if let Some(e) = &st.bars_err {
            return Err(e.clone());
        }
        Ok(st
            .bars
            .iter()
            .filter(|(no, _)| no == bar_no)
            .map(|(_, b)| b.clone())
            .collect())
    }

    async fn open_sell_trades(
        &self,
        party: PartyId,
        commodity: CommodityId,
    ) -> Result<Vec<OpenTrade>, Error> {
        let st = lock(&self.state);
        if let Some(e) = &st.trades_err {
            return Err(e.clone());
        }
        Ok(st
            .trades
            .iter()
            .filter(|(p, c, _)| *p == party && *c == commodity)
            .map(|(_, _, t)| t.clone())
            .collect())
    }

    async fn save_pinned(
        &self,
        _tx: &mut Box<dyn Tx>,
        lines: &[PlanLine],
        delivery_date: IstDate,
    ) -> Result<Vec<AllocationId>, Error> {
        let mut st = lock(&self.state);
        if let Some(bar) = st.take_before_save.take() {
            st.live.insert(bar);
        }
        let mut order: Vec<&PlanLine> = lines.iter().collect();
        order.sort_by_key(|l| l.bar_id);
        let stock_live: BTreeSet<BarId> = st
            .bars
            .iter()
            .filter(|(_, b)| b.live.is_some())
            .map(|(_, b)| b.id)
            .collect();
        for l in &order {
            if st.live.contains(&l.bar_id) || stock_live.contains(&l.bar_id) {
                st.staged.clear();
                return Err(Error::new(
                    ErrorCode::BarAllocated,
                    "allocation_bar_live_uq",
                ));
            }
        }
        let mut ids = Vec::with_capacity(lines.len());
        for l in lines {
            st.next_id += 1;
            let id = AllocationId::new(st.next_id);
            st.live.insert(l.bar_id);
            st.staged.push(SavedRow {
                id,
                line: *l,
                delivery_date,
            });
            ids.push(id);
        }
        Ok(ids)
    }
}

/// Commits staged rows into `saved`; dropping it without `commit` discards them.
pub struct FakeTx {
    state: Arc<Mutex<State>>,
    commit_err: Option<Error>,
}

#[async_trait]
impl Tx for FakeTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        if let Some(e) = &self.commit_err {
            return Err(e.clone());
        }
        let mut st = lock(&self.state);
        let rows: Vec<SavedRow> = st.staged.drain(..).collect();
        st.saved.extend(rows);
        st.commits += 1;
        Ok(())
    }
}

impl Drop for FakeTx {
    fn drop(&mut self) {
        let mut st = lock(&self.state);
        let rolled_back: Vec<BarId> = st.staged.drain(..).map(|r| r.line.bar_id).collect();
        for bar in rolled_back {
            st.live.remove(&bar);
        }
    }
}

/// Fixed clock (`toolaah-clock` `FakeClock` is not re-exported by `toolaah-ports`).
pub struct TestClock {
    pub now: UtcTime,
}

impl Clock for TestClock {
    fn now_utc(&self) -> UtcTime {
        self.now
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now)
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}
