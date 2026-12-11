//! Shared fixtures for the M03 idem tests: a stepped test clock and a service on an in-memory store.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_idem::idem::{ClaimRow, ClaimStore, IdemService, Key, MemStore, StoreError};
use toolaah_ports::{Clock, IstDate, Mono, StoredResult, Tx, UtcTime};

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

/// A [`ClaimStore`] that delegates to a [`MemStore`] and counts `release_own` calls (A27 batching).
pub struct CountingStore {
    pub inner: Arc<MemStore>,
    pub release_calls: AtomicUsize,
}

impl CountingStore {
    /// How many `release_own` calls reached the store.
    pub fn releases(&self) -> usize {
        self.release_calls.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl ClaimStore for CountingStore {
    async fn insert_or_read(
        &self,
        key: &Key,
        lease_until: Mono,
        request_hash: Option<&[u8; 32]>,
    ) -> Result<ClaimRow, StoreError> {
        self.inner
            .insert_or_read(key, lease_until, request_hash)
            .await
    }

    async fn take_over(
        &self,
        key: &Key,
        now: Mono,
        lease_until: Mono,
        count_attempt: bool,
    ) -> Result<Option<i32>, StoreError> {
        self.inner
            .take_over(key, now, lease_until, count_attempt)
            .await
    }

    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &Key,
        attempt_id: i32,
        result: StoredResult,
    ) -> Result<bool, StoreError> {
        self.inner.finish(tx, key, attempt_id, result).await
    }

    async fn expired(&self, now: Mono) -> Result<Vec<ClaimRow>, StoreError> {
        self.inner.expired(now).await
    }

    async fn fail(&self, key: &Key, now: Mono, note: StoredResult) -> Result<bool, StoreError> {
        self.inner.fail(key, now, note).await
    }

    async fn release_own(&self, pairs: &[(Key, i32)], now: Mono) -> Result<u64, StoreError> {
        self.release_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.release_own(pairs, now).await
    }
}

/// A service on a fresh in-memory store behind a [`CountingStore`].
pub struct CountingFixture {
    pub clock: Arc<StepClock>,
    pub store: Arc<MemStore>,
    pub counter: Arc<CountingStore>,
    pub svc: Arc<IdemService>,
}

impl CountingFixture {
    /// The clock's current monotonic reading.
    pub fn clock_now(&self) -> Mono {
        self.clock.monotonic()
    }
}

pub fn counting_fixture() -> CountingFixture {
    let clock = Arc::new(StepClock::default());
    let store = Arc::new(MemStore::default());
    let counter = Arc::new(CountingStore {
        inner: store.clone(),
        release_calls: AtomicUsize::new(0),
    });
    let svc = Arc::new(IdemService::new(
        clock.clone() as Arc<dyn Clock>,
        counter.clone() as Arc<dyn ClaimStore>,
    ));
    CountingFixture {
        clock,
        store,
        counter,
        svc,
    }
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
