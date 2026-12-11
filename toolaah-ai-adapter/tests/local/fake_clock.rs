//! Test time source with the same semantics as `toolaah_clock::FakeClock`
//! (moved only by `advance`, sleepers woken when due). toolaah-clock is not a
//! direct dependency of this crate; its `Clock` port comes via `toolaah_ports`.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use toolaah_ports::{Clock, IstDate, Mono, UtcTime};

struct State {
    mono: Duration,
    sleepers: Vec<(Duration, Waker)>,
}

#[derive(Clone)]
pub struct FakeClock {
    state: Arc<Mutex<State>>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeClock {
    pub fn new() -> FakeClock {
        FakeClock {
            state: Arc::new(Mutex::new(State {
                mono: Duration::ZERO,
                sleepers: Vec::new(),
            })),
        }
    }

    /// Moves monotonic time forward by `d` and wakes due sleepers.
    pub fn advance(&self, d: Duration) {
        let due: Vec<Waker> = {
            let mut s = lock(&self.state);
            s.mono = s.mono.saturating_add(d);
            let mono = s.mono;
            let (due, pending) = std::mem::take(&mut s.sleepers)
                .into_iter()
                .partition(|(at, _)| *at <= mono);
            s.sleepers = pending;
            due.into_iter().map(|(_, w)| w).collect()
        };
        for w in due {
            w.wake();
        }
    }
}

impl Clock for FakeClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(0)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(lock(&self.state).mono)
    }

    // `toolaah_clock::Sleep`.
    fn sleep_until(&self, deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(FakeSleep {
            state: Arc::clone(&self.state),
            deadline: deadline.as_duration(),
        })
    }
}

struct FakeSleep {
    state: Arc<Mutex<State>>,
    deadline: Duration,
}

impl Future for FakeSleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut s = lock(&self.state);
        if s.mono >= self.deadline {
            return Poll::Ready(());
        }
        s.sleepers.push((self.deadline, cx.waker().clone()));
        Poll::Pending
    }
}
