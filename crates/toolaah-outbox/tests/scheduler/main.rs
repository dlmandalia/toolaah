//! U1.47 M21 `scheduler` tests: the premium reminder pass against `toolaah-ports` mocks (AT-FR-72-a).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod scheduler {
    mod at_fr_72;
    mod errors;
    mod port;
}

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_outbox::scheduler::{
    AwaitingPremium, AwaitingTrade, PassOutcome, PremiumReminder, REMINDER_MIN_KEY,
};
use toolaah_ports::{
    Clock, Error, ErrorCode, IstDate, MockDb, MockOutbox, MockSettings, MockTx, Mono, OutboxKind,
    Setting, Tx, UtcTime,
};
use toolaah_types::{OutboxId, TradeId, Version};

/// Runs a future that never waits; mock futures are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// Start of every scenario: 2027-01-15T08:00:00Z.
pub const T0: UtcTime = UtcTime::from_unix_micros(1_800_000_000_000_000);

pub fn mins(m: u64) -> Duration {
    Duration::from_secs(m * 60)
}

pub fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

pub fn trade(id: i64, r#ref: &str, waiting_since: UtcTime, reminded: bool) -> AwaitingTrade {
    AwaitingTrade::new(TradeId::new(id), r#ref, waiting_since, reminded)
}

pub fn at(base: UtcTime, d: Duration) -> UtcTime {
    base.checked_add(d).unwrap()
}

/// Test copy of `toolaah_clock::FakeClock` (`new`, `advance`, `set`; monotonic starts at zero).
/// `toolaah-clock` is not a dependency of this crate, so the contract's `FakeClock` is out of reach.
#[derive(Clone)]
pub struct FakeClock {
    state: Arc<Mutex<(UtcTime, Duration)>>,
}

impl FakeClock {
    pub fn new(start: UtcTime) -> FakeClock {
        FakeClock {
            state: Arc::new(Mutex::new((start, Duration::ZERO))),
        }
    }

    pub fn advance(&self, d: Duration) {
        let mut s = self.state.lock().unwrap();
        s.0 = s.0.checked_add(d).unwrap();
        s.1 += d;
    }

    pub fn set(&self, t: UtcTime) {
        self.state.lock().unwrap().0 = t;
    }
}

impl Clock for FakeClock {
    fn now_utc(&self) -> UtcTime {
        self.state.lock().unwrap().0
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(self.state.lock().unwrap().1)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::pending())
    }
}

/// Faults the harness injects; each is the code the failing call returns.
#[derive(Clone, Copy, Default)]
pub struct Faults {
    pub settings: Option<ErrorCode>,
    pub tx: Option<ErrorCode>,
    pub list: Option<ErrorCode>,
    /// Fails the n-th `enqueue` call (1-based) of a pass.
    pub enqueue: Option<(usize, ErrorCode)>,
    pub commit: Option<ErrorCode>,
}

/// What the mocks saw.
#[derive(Default)]
pub struct Seen {
    pub settings_gets: usize,
    pub tx_calls: usize,
    pub list_calls: usize,
    pub enqueues: Vec<(OutboxKind, String)>,
    pub commit_calls: usize,
    pub commits_ok: usize,
}

struct State {
    setting: Option<String>,
    trades: Vec<AwaitingTrade>,
    faults: Faults,
    seen: Seen,
    pass_enqueues: usize,
}

type Shared = Arc<Mutex<State>>;

fn lock(s: &Shared) -> std::sync::MutexGuard<'_, State> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

fn fail(code: ErrorCode) -> Error {
    Error::new(code, "injected")
}

/// `AwaitingPremium` written as an implementor would: `#[async_trait]` with a plain `async fn`.
struct FakeSource(Shared);

#[async_trait]
impl AwaitingPremium for FakeSource {
    async fn list(&self, _tx: &mut Box<dyn Tx>) -> Result<Vec<AwaitingTrade>, Error> {
        let mut s = lock(&self.0);
        s.seen.list_calls += 1;
        match s.faults.list {
            Some(code) => Err(fail(code)),
            None => Ok(s.trades.clone()),
        }
    }
}

/// `PremiumReminder` wired to `MockDb`/`MockTx`/`MockSettings`/`MockOutbox`, a `FakeClock` and a fake source.
pub struct Harness {
    pub clock: FakeClock,
    pub reminder: PremiumReminder,
    state: Shared,
}

impl Harness {
    /// `setting` is the JSON text `Settings::get` returns; `None` means `NOT_FOUND`.
    pub fn new(setting: Option<&str>) -> Harness {
        let state: Shared = Arc::new(Mutex::new(State {
            setting: setting.map(str::to_owned),
            trades: Vec::new(),
            faults: Faults::default(),
            seen: Seen::default(),
            pass_enqueues: 0,
        }));
        let clock = FakeClock::new(T0);

        let mut settings = MockSettings::new();
        let s = Arc::clone(&state);
        settings.expect_get().returning(move |key: &str| {
            assert_eq!(key, REMINDER_MIN_KEY);
            let mut st = lock(&s);
            st.seen.settings_gets += 1;
            if let Some(code) = st.faults.settings {
                return Err(fail(code));
            }
            match &st.setting {
                Some(v) => Ok(Setting::new(key, Version::INITIAL, v.clone())),
                None => Err(Error::new(ErrorCode::NotFound, "setting not set")),
            }
        });
        settings.expect_set().never();

        let mut db = MockDb::new();
        let s = Arc::clone(&state);
        db.expect_tx().returning(move || {
            let mut st = lock(&s);
            st.seen.tx_calls += 1;
            st.pass_enqueues = 0;
            if let Some(code) = st.faults.tx {
                return Err(fail(code));
            }
            let mut tx = MockTx::new();
            let c = Arc::clone(&s);
            tx.expect_commit().returning(move || {
                let mut st = lock(&c);
                st.seen.commit_calls += 1;
                match st.faults.commit {
                    Some(code) => Err(fail(code)),
                    None => {
                        st.seen.commits_ok += 1;
                        Ok(())
                    }
                }
            });
            Ok(Box::new(tx) as Box<dyn Tx>)
        });
        db.expect_quorum_probe().never();

        let mut outbox = MockOutbox::new();
        let s = Arc::clone(&state);
        let next_id = Arc::new(AtomicUsize::new(1));
        outbox
            .expect_enqueue()
            .returning(move |_tx, kind: OutboxKind, payload: String| {
                let mut st = lock(&s);
                st.pass_enqueues += 1;
                st.seen.enqueues.push((kind, payload));
                if let Some((n, code)) = st.faults.enqueue
                    && n == st.pass_enqueues
                {
                    return Err(fail(code));
                }
                let id = next_id.fetch_add(1, Ordering::SeqCst);
                Ok(OutboxId::new(i64::try_from(id).unwrap()))
            });

        let reminder = PremiumReminder::new(
            Arc::new(db),
            Arc::new(settings),
            Arc::new(outbox),
            Arc::new(clock.clone()),
            Arc::new(FakeSource(Arc::clone(&state))),
        );
        Harness {
            clock,
            reminder,
            state,
        }
    }

    pub fn pass(&self) -> Result<PassOutcome, Error> {
        block_on(self.reminder.run_pass())
    }

    pub fn set_trades(&self, trades: Vec<AwaitingTrade>) {
        lock(&self.state).trades = trades;
    }

    pub fn set_setting(&self, value: Option<&str>) {
        lock(&self.state).setting = value.map(str::to_owned);
    }

    pub fn set_faults(&self, faults: Faults) {
        lock(&self.state).faults = faults;
    }

    /// Payloads enqueued so far; asserts each was a `Reminder`.
    pub fn payloads(&self) -> Vec<String> {
        lock(&self.state)
            .seen
            .enqueues
            .iter()
            .map(|(kind, p)| {
                assert_eq!(*kind, OutboxKind::Reminder);
                p.clone()
            })
            .collect()
    }

    pub fn seen<T>(&self, f: impl FnOnce(&Seen) -> T) -> T {
        f(&lock(&self.state).seen)
    }
}

/// The exact payload FR-72 queues for a trade.
pub fn payload(id: i64, trade_ref: &str, waited_min: u64) -> String {
    format!(r#"{{"trade_id":{id},"trade_ref":"{trade_ref}","waited_min":{waited_min}}}"#)
}
