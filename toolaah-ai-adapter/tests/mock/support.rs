//! Test-only helpers for the U1.79 mock step: a fake clock moved only by
//! `advance`, a scratch directory and a fixture-root snapshot.
//!
//! The crate depends on `toolaah-ports` (which re-exports `Clock`, `Mono`,
//! `UtcTime`) but not on `toolaah-clock`, so `toolaah_clock::FakeClock` is out
//! of reach (evidence/U1.79/defects.md). `FakeClock` below has the same
//! semantics: monotonic time starts at zero and moves only on `advance`,
//! which wakes due sleepers.

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, SystemTime};

use toolaah_ports::{Clock, IstDate, Mono, UtcTime};

/// `toolaah_clock::Sleep`, spelled out because `toolaah_clock` is not a
/// direct dependency of this crate.
type Sleep = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

struct ClockState {
    utc: UtcTime,
    mono: Duration,
    sleepers: Vec<(Duration, Waker)>,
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
        lock(&self.state).utc
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(lock(&self.state).mono)
    }

    fn sleep_until(&self, deadline: Mono) -> Sleep {
        Box::pin(FakeSleep {
            state: Arc::clone(&self.state),
            deadline: deadline.as_duration(),
        })
    }
}

struct FakeSleep {
    state: Arc<Mutex<ClockState>>,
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

/// Polls `fut` once with a no-op waker.
pub fn poll_once<F: Future + Unpin>(fut: &mut F) -> Poll<F::Output> {
    let mut cx = Context::from_waker(Waker::noop());
    Pin::new(fut).poll(&mut cx)
}

/// The committed fixture root, `tests/mock/fixtures`.
pub fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mock/fixtures")
}

/// A fresh, empty scratch directory under the temp dir, removed on drop.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("toolaah-u179-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Every file under `root`, with its size and mtime, sorted by path.
pub fn snapshot(root: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let meta = entry.metadata().unwrap();
            if meta.is_dir() {
                dirs.push(entry.path());
            } else {
                out.push((entry.path(), meta.len(), meta.modified().unwrap()));
            }
        }
    }
    out.sort();
    out
}
