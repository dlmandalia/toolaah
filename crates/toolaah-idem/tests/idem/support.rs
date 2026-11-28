//! Shared fixtures for the M03 idem tests: a stepped test clock and a service on an in-memory store.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use toolaah_idem::idem::{ClaimStore, IdemService, MemStore};
use toolaah_ports::{Clock, IstDate, Mono, StoredResult, UtcTime};

/// Test clock moved only by `advance`, standing in for `toolaah_clock::FakeClock`, which this crate
/// cannot name: `toolaah-clock` is not one of its dependencies (evidence/U1.4/defects.md D1).
#[derive(Default)]
pub struct StepClock {
    mono: Mutex<Duration>,
}

impl StepClock {
    /// Moves monotonic time forward by `d`, saturating at `Duration::MAX`.
    pub fn advance(&self, d: Duration) {
        let mut mono = self.mono.lock().unwrap_or_else(PoisonError::into_inner);
        *mono = mono.saturating_add(d);
    }
}

impl Clock for StepClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(0)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(*self.mono.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

/// A service on a fresh in-memory store, with handles to its clock and store.
pub struct Fixture {
    pub clock: Arc<StepClock>,
    pub store: Arc<MemStore>,
    pub svc: Arc<IdemService>,
}

impl Fixture {
    /// The clock's current monotonic reading.
    pub fn clock_now(&self) -> Mono {
        self.clock.monotonic()
    }
}

pub fn fixture() -> Fixture {
    let clock = Arc::new(StepClock::default());
    let store = Arc::new(MemStore::default());
    let svc = Arc::new(IdemService::new(
        clock.clone() as Arc<dyn Clock>,
        store.clone() as Arc<dyn ClaimStore>,
    ));
    Fixture { clock, store, svc }
}

pub fn at(d: Duration) -> Mono {
    Mono::from_duration(d)
}

pub fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

pub fn stored(status: u16, body: &str) -> StoredResult {
    let mut r = StoredResult::default();
    r.http_status = Some(status);
    r.result = Some(body.to_owned());
    r
}
