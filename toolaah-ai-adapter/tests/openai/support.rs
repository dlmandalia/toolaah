//! Test-only fakes for the U1.76 OpenAI step: a fake transport that records
//! every request and a fake clock moved only by `advance`.
//!
//! The crate depends on `toolaah-ports` (which re-exports `Clock`, `Mono`,
//! `UtcTime`) but not on `toolaah-clock`, so `toolaah_clock::FakeClock` is out
//! of reach. `FakeClock` below has the same semantics: monotonic time starts
//! at zero and moves only on `advance`, which wakes due sleepers.

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use toolaah_ai_adapter::openai::{
    OutgoingRequest, Reply, Transport, TransportError, TransportFuture,
};
use toolaah_ports::{Clock, IstDate, Mono, UtcTime};

/// The obviously fake key every fixture uses.
pub const FAKE_KEY: &str = "sk-test-FAKE-0000";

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

/// What the fake transport answers.
#[derive(Clone)]
pub enum Canned {
    Reply(u16, Vec<u8>),
    Fail(TransportError),
    /// A future that never completes; it counts its own drop.
    Never,
}

/// Counts drops of the `Never` future.
struct DropGuard(Arc<AtomicUsize>);

impl Drop for DropGuard {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// Fake transport: answers every call with the same canned reply and keeps
/// every request it was given.
pub struct FakeTransport {
    canned: Canned,
    calls: AtomicUsize,
    dropped: Arc<AtomicUsize>,
    sent: Mutex<Vec<OutgoingRequest>>,
}

impl FakeTransport {
    pub fn new(canned: Canned) -> Arc<FakeTransport> {
        Arc::new(FakeTransport {
            canned,
            calls: AtomicUsize::new(0),
            dropped: Arc::new(AtomicUsize::new(0)),
            sent: Mutex::new(Vec::new()),
        })
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    /// How many `Never` futures were dropped.
    pub fn dropped(&self) -> usize {
        self.dropped.load(Ordering::SeqCst)
    }

    pub fn sent(&self) -> MutexGuard<'_, Vec<OutgoingRequest>> {
        lock(&self.sent)
    }
}

impl Transport for FakeTransport {
    fn send(&self, req: OutgoingRequest) -> TransportFuture {
        self.calls.fetch_add(1, Ordering::SeqCst);
        lock(&self.sent).push(req);
        match self.canned.clone() {
            Canned::Reply(status, body) => Box::pin(async move { Ok(Reply { status, body }) }),
            Canned::Fail(e) => Box::pin(async move { Err(e) }),
            Canned::Never => {
                let guard = DropGuard(Arc::clone(&self.dropped));
                Box::pin(async move {
                    let _guard = guard;
                    std::future::pending().await
                })
            }
        }
    }
}

/// A key file in a fresh temp dir, removed on drop.
pub struct KeyFile {
    dir: PathBuf,
    path: PathBuf,
}

impl KeyFile {
    pub fn new(contents: &str) -> KeyFile {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("u176-openai-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert!(fs::create_dir_all(&dir).is_ok(), "create temp dir");
        let path = dir.join("openai_key");
        assert!(fs::write(&path, contents).is_ok(), "write key file");
        KeyFile { dir, path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn delete(&self) {
        assert!(fs::remove_file(&self.path).is_ok(), "delete key file");
    }

    /// File names in the temp dir, to show a call wrote nothing.
    pub fn listing(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

impl Drop for KeyFile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
