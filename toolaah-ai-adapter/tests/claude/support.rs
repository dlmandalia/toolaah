//! Test-only fakes for the U1.77 Claude step: a fake launcher that records
//! every spawn and stdin write and counts live processes and tree kills, and
//! a fake clock moved only by `advance`. CR-058 adds `Script::Helper`, a
//! spare helper with a simulated start-up time.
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

/// Builds a stream-json stdout from its lines, each newline-terminated.
pub fn lines(lines: &[serde_json::Value]) -> Vec<u8> {
    lines
        .iter()
        .map(|l| format!("{l}\n"))
        .collect::<String>()
        .into_bytes()
}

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
    /// A helper: writes nothing until its stdin is written and both
    /// `startup` after spawn and `answer` after the write have passed on the
    /// fake clock. Then writes `stdout` and, unless `linger`, exits with
    /// `ok`. A lingering helper never exits, like the real CLI in the second
    /// after its `result` line.
    Helper {
        startup: Duration,
        answer: Duration,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
        ok: bool,
        linger: bool,
    },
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

    /// A helper that is ready at once and lingers after `stdout`.
    pub fn helper(stdout: impl Into<Vec<u8>>) -> Script {
        Script::Helper {
            startup: Duration::ZERO,
            answer: Duration::ZERO,
            stdout: stdout.into(),
            stderr: Vec::new(),
            ok: true,
            linger: true,
        }
    }
}

#[derive(Default)]
struct Counters {
    spawned: Vec<CliCommand>,
    spawned_at: Vec<Duration>,
    writes: Vec<(usize, Vec<u8>)>,
    dead: Vec<usize>,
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

    /// Fake-clock time of each spawn, in spawn order.
    pub fn spawned_at(&self) -> Vec<Duration> {
        lock(&self.counters).spawned_at.clone()
    }

    /// Every `write_stdin`: the process's spawn index and the bytes.
    pub fn writes(&self) -> Vec<(usize, Vec<u8>)> {
        lock(&self.counters).writes.clone()
    }

    /// True once process `index` exited or was killed.
    pub fn is_dead(&self, index: usize) -> bool {
        lock(&self.counters).dead.contains(&index)
    }
}

impl Launcher for FakeLauncher {
    fn spawn(&self, cmd: CliCommand) -> io::Result<Box<dyn Process>> {
        let now = self.clock.monotonic().as_duration();
        let written = (!cmd.stdin.is_empty()).then_some(now);
        let index = {
            let mut c = lock(&self.counters);
            c.spawned.push(cmd);
            c.spawned_at.push(now);
            c.spawned.len() - 1
        };
        let script = lock(&self.scripts).pop_front().unwrap_or(Script::Hang);
        let mut helper = None;
        let (ok, stdout, stderr, took, hang) = match script {
            Script::SpawnFails => return Err(io::Error::from(io::ErrorKind::NotFound)),
            Script::Exit {
                ok,
                stdout,
                stderr,
                took,
            } => (ok, stdout, stderr, took, false),
            Script::Hang => (false, Vec::new(), Vec::new(), Duration::ZERO, true),
            Script::Helper {
                startup,
                answer,
                stdout,
                stderr,
                ok,
                linger,
            } => {
                helper = Some(HelperState {
                    ready: now + startup,
                    answer,
                    written,
                    linger,
                });
                (ok, stdout, stderr, Duration::ZERO, false)
            }
        };
        lock(&self.counters).live += 1;
        Ok(Box::new(FakeProcess {
            index,
            clock: self.clock.clone(),
            counters: Arc::clone(&self.counters),
            chunks: stdout.chunks(64 * 1024).map(<[u8]>::to_vec).collect(),
            stderr,
            ok,
            took: Some(took),
            hang,
            helper,
            alive: true,
        }))
    }
}

/// A helper's timing: start-up done at `ready`, answer due `answer` after
/// the stdin write.
struct HelperState {
    ready: Duration,
    answer: Duration,
    written: Option<Duration>,
    linger: bool,
}

struct FakeProcess {
    index: usize,
    clock: FakeClock,
    counters: Arc<Mutex<Counters>>,
    chunks: VecDeque<Vec<u8>>,
    stderr: Vec<u8>,
    ok: bool,
    took: Option<Duration>,
    hang: bool,
    helper: Option<HelperState>,
    alive: bool,
}

impl FakeProcess {
    fn end(&mut self) {
        if self.alive {
            self.alive = false;
            let mut c = lock(&self.counters);
            c.live -= 1;
            c.dead.push(self.index);
        }
    }
}

impl Process for FakeProcess {
    fn read_stdout(&mut self) -> ProcFuture<'_, io::Result<Option<Vec<u8>>>> {
        if self.hang {
            return Box::pin(std::future::pending());
        }
        if let Some(h) = &self.helper {
            // A helper answers only once its stdin was written.
            let Some(written) = h.written else {
                return Box::pin(std::future::pending());
            };
            let due = h.ready.max(written + h.answer);
            let linger = h.linger;
            let sleep = self.clock.sleep_until(Mono::from_duration(due));
            let chunk = self.chunks.pop_front();
            return Box::pin(async move {
                sleep.await;
                match chunk {
                    None if linger => std::future::pending().await,
                    chunk => Ok(chunk),
                }
            });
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

    fn write_stdin(&mut self, bytes: Vec<u8>) -> ProcFuture<'_, io::Result<()>> {
        let now = self.clock.monotonic().as_duration();
        lock(&self.counters).writes.push((self.index, bytes));
        let written = match &mut self.helper {
            Some(h) if self.alive && h.written.is_none() => {
                h.written = Some(now);
                Ok(())
            }
            _ => Err(io::Error::from(io::ErrorKind::BrokenPipe)),
        };
        Box::pin(async move { written })
    }
}
