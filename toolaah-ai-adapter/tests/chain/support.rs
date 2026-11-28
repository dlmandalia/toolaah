//! Fakes for the chain tests: a fake clock, fake providers and a driver that
//! moves the fake clock to the next sleeper whenever the adapter is stuck.
//!
//! This crate depends on `toolaah-ports` (which re-exports `Clock`, `Mono`,
//! `UtcTime`) but not on `toolaah-clock`, so `toolaah_clock::FakeClock` is out
//! of reach (evidence/U1.74/defects.md D2). `FakeClock` below has the same
//! semantics: monotonic time starts at zero and moves only on `advance`, which
//! wakes due sleepers.

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use toolaah_ai_adapter::chain::{CallFailure, CallFuture, CallOk, ChainProvider, ProviderKind};
use toolaah_ports::{Clock, ExtractRequest, IstDate, Mono, UtcTime};

/// `toolaah_clock::Sleep`, spelled out because `toolaah_clock` is not a
/// direct dependency of this crate.
type Sleep = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

struct ClockState {
    utc: UtcTime,
    mono: Duration,
    next_id: u64,
    sleepers: Vec<(u64, Duration, Waker)>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Fake time source; clones share state.
#[derive(Clone)]
pub struct FakeClock {
    state: Arc<Mutex<ClockState>>,
}

impl FakeClock {
    pub fn new(start: UtcTime) -> FakeClock {
        FakeClock {
            state: Arc::new(Mutex::new(ClockState {
                utc: start,
                mono: Duration::ZERO,
                next_id: 0,
                sleepers: Vec::new(),
            })),
        }
    }

    /// Moves time forward by `d` and wakes every sleeper that is now due.
    pub fn advance(&self, d: Duration) {
        let due: Vec<Waker> = {
            let mut s = lock(&self.state);
            s.mono += d;
            s.utc = s.utc.checked_add(d).unwrap_or(s.utc);
            let mono = s.mono;
            let (due, pending) = std::mem::take(&mut s.sleepers)
                .into_iter()
                .partition(|(_, at, _)| *at <= mono);
            s.sleepers = pending;
            due.into_iter().map(|(_, _, w)| w).collect()
        };
        for w in due {
            w.wake();
        }
    }

    /// The earliest deadline of a live sleeper, if any.
    fn next_deadline(&self) -> Option<Duration> {
        lock(&self.state)
            .sleepers
            .iter()
            .map(|(_, at, _)| *at)
            .min()
    }
}

impl Clock for FakeClock {
    fn now_utc(&self) -> UtcTime {
        lock(&self.state).utc
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(lock(&self.state).mono)
    }

    fn sleep_until(&self, deadline: Mono) -> Sleep {
        let id = {
            let mut s = lock(&self.state);
            s.next_id += 1;
            s.next_id
        };
        Box::pin(FakeSleep {
            state: Arc::clone(&self.state),
            id,
            deadline: deadline.as_duration(),
        })
    }
}

struct FakeSleep {
    state: Arc<Mutex<ClockState>>,
    id: u64,
    deadline: Duration,
}

impl Future for FakeSleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut s = lock(&self.state);
        if s.mono >= self.deadline {
            return Poll::Ready(());
        }
        let id = self.id;
        s.sleepers.retain(|(sid, _, _)| *sid != id);
        s.sleepers.push((id, self.deadline, cx.waker().clone()));
        Poll::Pending
    }
}

impl Drop for FakeSleep {
    fn drop(&mut self) {
        let id = self.id;
        lock(&self.state).sleepers.retain(|(sid, _, _)| *sid != id);
    }
}

/// Polls `fut` to completion. Whenever it is pending, the fake clock jumps
/// to the earliest live sleeper; nothing waits in real time.
pub fn drive<F: Future>(clock: &FakeClock, fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
        let Some(at) = clock.next_deadline() else {
            panic!("adapter is pending with no sleeper to wake it");
        };
        let now = clock.monotonic().as_duration();
        clock.advance(at.saturating_sub(now));
    }
}

/// What a fake provider does when called.
#[derive(Clone)]
pub enum Behave {
    /// Uses `after` of fake time, then succeeds with this json and model.
    Ok {
        after: Duration,
        json: &'static str,
        model: &'static str,
    },
    /// Uses `after` of fake time, then fails with `failure`.
    Fail {
        after: Duration,
        failure: CallFailure,
    },
    /// Never finishes on its own.
    Hang,
}

/// A fake provider that counts its calls and records when it started and
/// which deadline it was given.
pub struct FakeProvider {
    kind: ProviderKind,
    behave: Behave,
    clock: FakeClock,
    calls: AtomicUsize,
    seen: Mutex<Vec<(Mono, Mono)>>,
}

impl FakeProvider {
    pub fn new(kind: ProviderKind, behave: Behave, clock: &FakeClock) -> Arc<FakeProvider> {
        Arc::new(FakeProvider {
            kind,
            behave,
            clock: clock.clone(),
            calls: AtomicUsize::new(0),
            seen: Mutex::new(Vec::new()),
        })
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    /// `(start, deadline)` for every call, in call order.
    pub fn seen(&self) -> Vec<(Mono, Mono)> {
        lock(&self.seen).clone()
    }
}

impl ChainProvider for FakeProvider {
    fn kind(&self) -> ProviderKind {
        self.kind
    }

    fn call(&self, _req: &ExtractRequest, deadline: Mono) -> CallFuture {
        self.calls.fetch_add(1, Ordering::SeqCst);
        lock(&self.seen).push((self.clock.monotonic(), deadline));
        let clock = self.clock.clone();
        match self.behave.clone() {
            Behave::Ok { after, json, model } => Box::pin(async move {
                clock.advance(after);
                Ok(CallOk {
                    json: json.to_owned(),
                    model: model.to_owned(),
                })
            }),
            Behave::Fail { after, failure } => Box::pin(async move {
                clock.advance(after);
                Err(failure)
            }),
            Behave::Hang => Box::pin(std::future::pending()),
        }
    }
}
