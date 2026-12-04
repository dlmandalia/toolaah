//! Hand fakes for the FUTURE gate: an in-memory `FutureGateStore` and a clock that counts reads.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use toolaah_alloc::future_gate::{FutureGateStore, GateTrade};
use toolaah_ports::{Clock, Error, IstDate, Mono, UtcTime};
use toolaah_types::TradeId;

#[derive(Default)]
pub struct State {
    /// Sell trades, returned unfiltered so the gate's own predicate is what is tested.
    pub rows: Vec<GateTrade>,
    /// The `today` of every `due_sell_trades` call.
    pub due_calls: Vec<IstDate>,
    /// Number of `sell_trade` calls.
    pub one_calls: u32,
    /// Error every store call returns.
    pub err: Option<Error>,
}

pub fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Default)]
pub struct FakeStore {
    pub state: Arc<Mutex<State>>,
}

impl FakeStore {
    pub fn with(rows: Vec<GateTrade>) -> FakeStore {
        let s = FakeStore::default();
        lock(&s.state).rows = rows;
        s
    }

    pub fn due_calls(&self) -> Vec<IstDate> {
        lock(&self.state).due_calls.clone()
    }

    pub fn one_calls(&self) -> u32 {
        lock(&self.state).one_calls
    }
}

impl FutureGateStore for FakeStore {
    async fn due_sell_trades(&self, today: IstDate) -> Result<Vec<GateTrade>, Error> {
        let mut st = lock(&self.state);
        st.due_calls.push(today);
        if let Some(e) = &st.err {
            return Err(e.clone());
        }
        Ok(st.rows.clone())
    }

    async fn sell_trade(&self, id: TradeId) -> Result<Option<GateTrade>, Error> {
        let mut st = lock(&self.state);
        st.one_calls += 1;
        if let Some(e) = &st.err {
            return Err(e.clone());
        }
        Ok(st.rows.iter().find(|t| t.id == id).cloned())
    }
}

/// Fixed clock that counts `today_ist` reads (`toolaah-clock` `FakeClock` has no counter).
pub struct CountingClock {
    pub now: UtcTime,
    pub today_calls: AtomicU32,
}

impl CountingClock {
    pub fn at(now: UtcTime) -> Arc<CountingClock> {
        Arc::new(CountingClock {
            now,
            today_calls: AtomicU32::new(0),
        })
    }

    pub fn today_calls(&self) -> u32 {
        self.today_calls.load(Ordering::SeqCst)
    }
}

impl Clock for CountingClock {
    fn now_utc(&self) -> UtcTime {
        self.now
    }

    fn today_ist(&self) -> IstDate {
        self.today_calls.fetch_add(1, Ordering::SeqCst);
        IstDate::from_utc(self.now)
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}
