#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! M00 injectable time source: the `Clock` port, `SystemClock` and `FakeClock` (03-hld-test §4, ADR-019).

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MICROS_PER_DAY: i128 = 86_400_000_000;
/// IST is a fixed UTC+05:30 with no DST.
const IST_OFFSET_MICROS: i128 = 19_800_000_000;

/// Wall-clock instant in microseconds since the Unix epoch, like Postgres `timestamptz` (03-hld-test §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UtcTime(i64);

impl UtcTime {
    /// Builds an instant from microseconds since the Unix epoch (03-hld-test §4).
    pub const fn from_unix_micros(micros: i64) -> UtcTime {
        UtcTime(micros)
    }

    /// Returns microseconds since the Unix epoch (03-hld-test §4).
    pub const fn unix_micros(self) -> i64 {
        self.0
    }

    /// Moves the instant forward, or `None` past the `i64` range (03-hld-test §4).
    pub fn checked_add(self, d: Duration) -> Option<UtcTime> {
        let micros = i64::try_from(d.as_micros()).ok()?;
        self.0.checked_add(micros).map(UtcTime)
    }
}

/// Calendar date in IST (UTC+05:30, proleptic Gregorian), the business trade day (03-hld-test §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IstDate {
    /// Gregorian year (03-hld-test §4).
    pub year: i32,
    /// Month, 1 to 12 (03-hld-test §4).
    pub month: u8,
    /// Day of the month, 1 to 31 (03-hld-test §4).
    pub day: u8,
}

impl IstDate {
    /// The IST calendar date of a UTC instant (03-hld-test §4).
    pub fn from_utc(t: UtcTime) -> IstDate {
        let local = i128::from(t.0) + IST_OFFSET_MICROS;
        civil_from_days(local.div_euclid(MICROS_PER_DAY))
    }
}

/// Days since 1970-01-01 to a Gregorian date (H. Hinnant's integer civil_from_days).
fn civil_from_days(days: i128) -> IstDate {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i128::from(month <= 2);
    // The i64 microsecond range spans about +-292,000 years, so every field fits.
    IstDate {
        year: year as i32,
        month: month as u8,
        day: day as u8,
    }
}

/// Monotonic reading: time elapsed since the clock's own origin (03-hld-test §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Mono(Duration);

impl Mono {
    /// Builds a reading from a duration since the clock's origin (03-hld-test §4).
    pub const fn from_duration(d: Duration) -> Mono {
        Mono(d)
    }

    /// Returns the duration since the clock's origin (03-hld-test §4).
    pub const fn as_duration(self) -> Duration {
        self.0
    }

    /// Moves the reading forward, or `None` on overflow (03-hld-test §4).
    pub fn checked_add(self, d: Duration) -> Option<Mono> {
        self.0.checked_add(d).map(Mono)
    }
}

/// Executor-agnostic future returned by `Clock::sleep_until` (03-hld-test §4).
pub type Sleep = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

/// Port every module takes for business time; no module reads system time itself (03-hld-test §4, ADR-019).
pub trait Clock: Send + Sync {
    /// Current wall-clock instant (03-hld-test §4).
    fn now_utc(&self) -> UtcTime;
    /// Current IST calendar date (03-hld-test §4).
    fn today_ist(&self) -> IstDate;
    /// Current monotonic reading (03-hld-test §4).
    fn monotonic(&self) -> Mono;
    /// Future that completes once `monotonic() >= deadline` (03-hld-test §4).
    fn sleep_until(&self, deadline: Mono) -> Sleep;
}

/// Real time source; built only in binaries' `main`, never in tests or library code (03-hld-test §4).
#[derive(Clone, Copy, Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// Starts a system clock whose monotonic origin is now (03-hld-test §4).
    // SystemClock is the one place the root clippy.toml time ban points to.
    #[allow(clippy::disallowed_methods)]
    pub fn new() -> SystemClock {
        SystemClock {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    /// Same as `SystemClock::new` (03-hld-test §4).
    fn default() -> SystemClock {
        SystemClock::new()
    }
}

fn micros_i64(d: Duration) -> i64 {
    i64::try_from(d.as_micros()).unwrap_or(i64::MAX)
}

impl Clock for SystemClock {
    #[allow(clippy::disallowed_methods)]
    fn now_utc(&self) -> UtcTime {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => UtcTime(micros_i64(d)),
            Err(e) => UtcTime(-micros_i64(e.duration())),
        }
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono(self.origin.elapsed())
    }

    fn sleep_until(&self, deadline: Mono) -> Sleep {
        Box::pin(SystemSleep {
            origin: self.origin,
            deadline: deadline.0,
            timer: Arc::new((Mutex::new(Timer::default()), Condvar::new())),
            spawned: false,
        })
    }
}

#[derive(Default)]
struct Timer {
    waker: Option<Waker>,
    cancelled: bool,
}

type SharedTimer = Arc<(Mutex<Timer>, Condvar)>;

struct SystemSleep {
    origin: Instant,
    deadline: Duration,
    timer: SharedTimer,
    spawned: bool,
}

/// Helper thread body: waits until the deadline or cancellation, then wakes the latest waker.
fn run_timer(origin: Instant, deadline: Duration, timer: SharedTimer) {
    let (state, cvar) = &*timer;
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if guard.cancelled {
            return;
        }
        let now = origin.elapsed();
        if now >= deadline {
            break;
        }
        guard = match cvar.wait_timeout(guard, deadline.saturating_sub(now)) {
            Ok((g, _)) => g,
            Err(e) => e.into_inner().0,
        };
    }
    let latest = guard.waker.take();
    drop(guard);
    if let Some(w) = latest {
        w.wake();
    }
}

impl Future for SystemSleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let this = self.get_mut();
        let now = this.origin.elapsed();
        if now >= this.deadline {
            return Poll::Ready(());
        }
        this.timer
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .waker = Some(cx.waker().clone());
        if !this.spawned {
            let (origin, deadline, timer) = (this.origin, this.deadline, Arc::clone(&this.timer));
            let spawned = thread::Builder::new().spawn(move || run_timer(origin, deadline, timer));
            match spawned {
                Ok(_) => this.spawned = true,
                // No thread available: ask to be polled again and retry the spawn then.
                Err(_) => cx.waker().wake_by_ref(),
            }
        }
        Poll::Pending
    }
}

impl Drop for SystemSleep {
    /// Cancels the helper thread so a dropped sleep frees its thread and waker at once.
    fn drop(&mut self) {
        let (state, cvar) = &*self.timer;
        let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.cancelled = true;
        guard.waker = None;
        drop(guard);
        cvar.notify_all();
    }
}

struct Sleeper {
    id: u64,
    deadline: Duration,
    waker: Waker,
}

struct FakeState {
    utc: UtcTime,
    mono: Duration,
    next_id: u64,
    sleepers: Vec<Sleeper>,
}

type Shared = Arc<Mutex<FakeState>>;

fn lock(state: &Shared) -> MutexGuard<'_, FakeState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Test time source moved only by `set` and `advance`; clones share state (03-hld-test §4, ADR-019).
#[derive(Clone)]
pub struct FakeClock {
    state: Shared,
}

impl FakeClock {
    /// Starts a fake clock at `start` with monotonic at zero (03-hld-test §4).
    pub fn new(start: UtcTime) -> FakeClock {
        FakeClock {
            state: Arc::new(Mutex::new(FakeState {
                utc: start,
                mono: Duration::ZERO,
                next_id: 0,
                sleepers: Vec::new(),
            })),
        }
    }

    /// Moves wall and monotonic time forward by `d` and wakes due sleepers (03-hld-test §4).
    pub fn advance(&self, d: Duration) {
        let due: Vec<Waker> = {
            let mut s = lock(&self.state);
            s.utc = s.utc.checked_add(d).unwrap_or(UtcTime(i64::MAX));
            s.mono = s.mono.saturating_add(d);
            let mono = s.mono;
            let (due, pending) = std::mem::take(&mut s.sleepers)
                .into_iter()
                .partition(|sl| sl.deadline <= mono);
            s.sleepers = pending;
            due.into_iter().map(|sl| sl.waker).collect()
        };
        for w in due {
            w.wake();
        }
    }

    /// Replaces wall time only; monotonic time never moves backwards (03-hld-test §4).
    pub fn set(&self, t: UtcTime) {
        lock(&self.state).utc = t;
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
        Mono(lock(&self.state).mono)
    }

    fn sleep_until(&self, deadline: Mono) -> Sleep {
        let id = {
            let mut s = lock(&self.state);
            let id = s.next_id;
            s.next_id = s.next_id.wrapping_add(1);
            id
        };
        Box::pin(FakeSleep {
            state: Arc::clone(&self.state),
            id,
            deadline: deadline.0,
        })
    }
}

struct FakeSleep {
    state: Shared,
    id: u64,
    deadline: Duration,
}

impl Future for FakeSleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut s = lock(&self.state);
        if s.mono >= self.deadline {
            s.sleepers.retain(|sl| sl.id != self.id);
            return Poll::Ready(());
        }
        let waker = cx.waker().clone();
        match s.sleepers.iter_mut().find(|sl| sl.id == self.id) {
            Some(sl) => sl.waker = waker,
            None => s.sleepers.push(Sleeper {
                id: self.id,
                deadline: self.deadline,
                waker,
            }),
        }
        Poll::Pending
    }
}

impl Drop for FakeSleep {
    fn drop(&mut self) {
        lock(&self.state).sleepers.retain(|sl| sl.id != self.id);
    }
}
