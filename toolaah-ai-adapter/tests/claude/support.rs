//! Test-only fakes for the U1.77 Claude step: a fake launcher that records
//! every spawn and counts live processes and tree kills, and a fake clock
//! moved only by `advance`.
//!
//! The crate depends on `toolaah-ports` (which re-exports `Clock`, `Mono`,
//! `UtcTime`) but not on `toolaah-clock`, so `toolaah_clock::FakeClock` is out
//! of reach. `FakeClock` below has the same semantics: monotonic time starts
//! at zero and moves only on `advance`, which wakes due sleepers.

use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use toolaah_ai_adapter::claude::{CliCommand, Launcher, ProcFuture, Process};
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
    pub fn new() -> FakeClock {
        FakeClock {
            state: Arc::new(Mutex::new(ClockState {
                utc: UtcTime::from_unix_micros(1_795_000_000_000_000),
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

/// What the next spawned fake process does.
#[derive(Clone)]
pub enum Script {
    /// `spawn` fails, as for a missing program.
    SpawnFails,
    /// Writes `stdout` (in 64 KiB chunks) and `stderr`, takes `took` on the
    /// fake clock, then exits with `ok` (exit 0) or non-zero.
    Exit {
        ok: bool,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
        took: Duration,
    },
    /// Never writes and never exits.
    Hang,
}

impl Script {
    pub fn ok(stdout: impl Into<Vec<u8>>) -> Script {
        Script::Exit {
            ok: true,
            stdout: stdout.into(),
            stderr: Vec::new(),
            took: Duration::ZERO,
        }
    }

    pub fn failed(stdout: impl Into<Vec<u8>>, stderr: impl Into<Vec<u8>>) -> Script {
        Script::Exit {
            ok: false,
            stdout: stdout.into(),
            stderr: stderr.into(),
            took: Duration::ZERO,
        }
    }
}

#[derive(Default)]
struct Counters {
    spawned: Vec<CliCommand>,
    live: usize,
    kills: usize,
}

/// Fake launcher: plays queued scripts and records every spawn.
pub struct FakeLauncher {
    clock: FakeClock,
    scripts: Mutex<VecDeque<Script>>,
    counters: Arc<Mutex<Counters>>,
}

impl FakeLauncher {
    pub fn new(clock: &FakeClock) -> Arc<FakeLauncher> {
        Arc::new(FakeLauncher {
            clock: clock.clone(),
            scripts: Mutex::new(VecDeque::new()),
            counters: Arc::new(Mutex::new(Counters::default())),
        })
    }

    pub fn push(&self, script: Script) {
        lock(&self.scripts).push_back(script);
    }

    /// Every command passed to `spawn`, including failed spawns.
    pub fn spawned(&self) -> Vec<CliCommand> {
        lock(&self.counters).spawned.clone()
    }

    /// Fake processes spawned and neither exited nor killed.
    pub fn live(&self) -> usize {
        lock(&self.counters).live
    }

    /// Calls to `kill_tree`.
    pub fn kills(&self) -> usize {
        lock(&self.counters).kills
    }
}

impl Launcher for FakeLauncher {
    fn spawn(&self, cmd: CliCommand) -> io::Result<Box<dyn Process>> {
        lock(&self.counters).spawned.push(cmd);
        let script = lock(&self.scripts).pop_front().unwrap_or(Script::Hang);
        let (ok, stdout, stderr, took, hang) = match script {
            Script::SpawnFails => return Err(io::Error::from(io::ErrorKind::NotFound)),
            Script::Exit {
                ok,
                stdout,
                stderr,
                took,
            } => (ok, stdout, stderr, took, false),
            Script::Hang => (false, Vec::new(), Vec::new(), Duration::ZERO, true),
        };
        lock(&self.counters).live += 1;
        Ok(Box::new(FakeProcess {
            clock: self.clock.clone(),
            counters: Arc::clone(&self.counters),
            chunks: stdout.chunks(64 * 1024).map(<[u8]>::to_vec).collect(),
            stderr,
            ok,
            took: Some(took),
            hang,
            alive: true,
        }))
    }
}

struct FakeProcess {
    clock: FakeClock,
    counters: Arc<Mutex<Counters>>,
    chunks: VecDeque<Vec<u8>>,
    stderr: Vec<u8>,
    ok: bool,
    took: Option<Duration>,
    hang: bool,
    alive: bool,
}

impl FakeProcess {
    fn end(&mut self) {
        if self.alive {
            self.alive = false;
            lock(&self.counters).live -= 1;
        }
    }
}

impl Process for FakeProcess {
    fn read_stdout(&mut self) -> ProcFuture<'_, io::Result<Option<Vec<u8>>>> {
        if self.hang {
            return Box::pin(std::future::pending());
        }
        if let Some(d) = self.took.take() {
            self.clock.advance(d);
        }
        let chunk = self.chunks.pop_front();
        Box::pin(async move { Ok(chunk) })
    }

    fn read_stderr(&mut self) -> ProcFuture<'_, Vec<u8>> {
        let stderr = std::mem::take(&mut self.stderr);
        Box::pin(async move { stderr })
    }

    fn wait(&mut self) -> ProcFuture<'_, io::Result<bool>> {
        let ok = self.alive && self.ok;
        self.end();
        Box::pin(async move { Ok(ok) })
    }

    fn kill_tree(&mut self) {
        lock(&self.counters).kills += 1;
        self.end();
    }
}
