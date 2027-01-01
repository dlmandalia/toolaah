//! ORDER: 60
//! Worker `ack_gate`: the startup/UNKNOWN ack gate behind `AppState.ack` (04-lld/02-w2-core-bin §1
//! ack rule, §2 `ack_gate`, §4 "quorum read"; 04-lld/02-w2-standby §6; ADR-017/ADR-018 M2).
//!
//! - **Trigger.** Polls every [`POLL_IDLE`], and every [`POLL_WAITING`] while an UNKNOWN or
//!   startup row waits, timed on `Clock`.
//! - **DB class.** Only the dedicated `toolaah_mon` connection (`AppState.mon`), never a pool.
//! - **Concurrency.** 1 poller; any number of waiters.
//! - **Contract.** `db.sync_mode` sets the standbys needed: `vps` 1, `async` 0, `single_node` 0
//!   (the explicit PC-only opt-in, CR-205); `any1`/`any2` are reserved and refused as 3001 rather
//!   than guessed. `wait(lsn)` resolves once enough listed standbys report `flush_lsn >= lsn`; with
//!   0 needed, once a read has succeeded within 1 s. While the quorum is stale (last good read older
//!   than 1 s, a needed standby not streaming, or flush lag over 50 ms) it returns 3001
//!   `QUORUM_LOST`; `vps` never degrades to async or `single_node`. New commits never call it (M2):
//!   only UNKNOWN rows and pre-restart rows up to L0 do. Each read updates `AppState.ready` (quorum
//!   time, streaming, lag) for `/readyz` and M35.
//! - **Reconnect** (CR-215). After a Postgres restart, `toolaah_db::db::MonConn` under `PgMon`
//!   reopens the mon connection with a backoff of 200 ms doubling to a 2 s cap; a read inside the
//!   backoff window fails at once without a socket. A failed read records nothing, so the quorum
//!   goes stale within 1 s and `/readyz` is 503; the first good read makes it fresh again and
//!   `/readyz` returns to 200 with no core restart. The gate logs one line on the first failure,
//!   one per real reconnect attempt that fails (not the refusals inside the backoff window), and
//!   one `replication read recovered after <ms> ms` line on the first good read after failures.
//!
//! The registered [`spawn`] builds its gate from `AppState::sync_mode` and
//! `AppState::sync_standbys`, which `app::start` sets from `site.toml` with
//! `StateBuilder::set_sync` (default `vps` on `["vps"]`, A26 FINAL). It fills the `ack` slot on the
//! first fresh read, so `/readyz` stays 503 until the quorum has been seen.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::task::JoinHandle;
use toolaah_clock::{Clock, Mono};
use toolaah_db::db::RECONNECTING;
use toolaah_ports::{Error, ErrorCode};

use super::outbox::supervise;
use crate::config;
use crate::state::{
    AckGate, AppState, BoxFut, MAX_FLUSH_LAG_MS, Mon, QUORUM_FRESH, Readiness, Shutdown, Standby,
};

/// Poll period with nothing waiting.
pub const POLL_IDLE: Duration = Duration::from_millis(500);
/// Poll period while an UNKNOWN/startup row waits.
pub const POLL_WAITING: Duration = Duration::from_millis(100);

/// `db.sync_mode` (04-lld/02-w2-core-bin §3, A26 FINAL).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncMode {
    /// No standby needed.
    Async,
    /// `FIRST 1 (vps)`: the shipped mode.
    Vps,
    /// Reserved.
    Any1,
    /// Reserved.
    Any2,
    /// No standby: the PC-only mode (CR-205).
    SingleNode,
}

/// The gate mode for a configured `db.sync_mode`, one to one.
impl From<config::SyncMode> for SyncMode {
    fn from(mode: config::SyncMode) -> SyncMode {
        match mode {
            config::SyncMode::Async => Self::Async,
            config::SyncMode::Vps => Self::Vps,
            config::SyncMode::Any1 => Self::Any1,
            config::SyncMode::Any2 => Self::Any2,
            config::SyncMode::SingleNode => Self::SingleNode,
        }
    }
}

impl SyncMode {
    /// Standbys needed; `None` for the reserved modes, which this gate refuses.
    pub fn needed(self) -> Option<usize> {
        match self {
            SyncMode::Async | SyncMode::SingleNode => Some(0),
            SyncMode::Vps => Some(1),
            SyncMode::Any1 | SyncMode::Any2 => None,
        }
    }
}

#[derive(Default)]
struct Quorum {
    /// Time of the last successful read.
    last_read: Option<Mono>,
    /// Highest LSN flushed on the needed standbys at the last read.
    flushed: u64,
    /// Needed standbys streaming at the last read.
    streaming: bool,
    /// Largest flush lag among them, ms.
    lag_ms: u64,
    /// LSNs waiters are waiting for.
    waiting: Vec<u64>,
}

/// The run of failed reads since the last good one, for bounded logging (CR-215).
#[derive(Default)]
pub struct Failures {
    since: Option<Mono>,
}

impl Failures {
    /// The line to log for a failed read at `now`: the first failure and every real reconnect
    /// attempt, not a refusal inside the mon backoff window.
    pub fn failed(&mut self, e: &Error, now: Mono) -> Option<String> {
        let first = self.since.is_none();
        if first {
            self.since = Some(now);
        }
        (first || !e.detail.starts_with(RECONNECTING))
            .then(|| format!("toolaah-core-bin: ack_gate: replication read failed: {e}"))
    }

    /// The line to log for a good read at `now`: the recovery, once, after failures.
    pub fn ok(&mut self, now: Mono) -> Option<String> {
        let since = self.since.take()?;
        let ms = now
            .as_duration()
            .saturating_sub(since.as_duration())
            .as_millis();
        Some(format!(
            "toolaah-core-bin: ack_gate: replication read recovered after {ms} ms"
        ))
    }
}

/// The ack gate: one poller on the mon connection and the waiters it releases.
pub struct Gate {
    mon: Arc<dyn Mon>,
    clock: Arc<dyn Clock>,
    ready: Arc<Readiness>,
    mode: SyncMode,
    names: Vec<String>,
    quorum: Mutex<Quorum>,
    failures: Mutex<Failures>,
    polled: Notify,
    waiter: Notify,
}

impl Gate {
    /// A gate reading `pg_stat_replication` through `mon` for the standbys in `names`.
    pub fn new(
        mon: Arc<dyn Mon>,
        clock: Arc<dyn Clock>,
        ready: Arc<Readiness>,
        mode: SyncMode,
        names: Vec<String>,
    ) -> Gate {
        Gate {
            mon,
            clock,
            ready,
            mode,
            names,
            quorum: Mutex::new(Quorum::default()),
            failures: Mutex::new(Failures::default()),
            polled: Notify::new(),
            waiter: Notify::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Quorum> {
        self.quorum.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One read of `pg_stat_replication` on the mon connection.
    pub async fn poll_once(&self) {
        let read = self.mon.standbys().await;
        let now = self.clock.monotonic();
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        let line = match &read {
            Ok(_) => failures.ok(now),
            Err(e) => failures.failed(e, now),
        };
        drop(failures);
        if let Some(line) = line {
            eprintln!("{line}");
        }
        if let Ok(rows) = read {
            let (flushed, streaming, lag_ms) = self.tally(&rows);
            {
                let mut q = self.lock();
                q.last_read = Some(now);
                q.flushed = flushed;
                q.streaming = streaming;
                q.lag_ms = lag_ms;
            }
            self.ready.set_quorum_ok_at(now);
            self.ready.set_streaming(streaming);
            self.ready.set_flush_lag_ms(lag_ms);
        }
        self.polled.notify_waiters();
    }

    /// LSN flushed on the needed standbys, whether they all stream, and their largest lag.
    fn tally(&self, rows: &[Standby]) -> (u64, bool, u64) {
        let Some(needed) = self.mode.needed() else {
            return (0, false, 0);
        };
        if needed == 0 {
            return (u64::MAX, true, 0);
        }
        let mut listed: Vec<&Standby> = rows
            .iter()
            .filter(|r| r.streaming && self.names.contains(&r.name))
            .collect();
        if listed.len() < needed {
            return (0, false, 0);
        }
        listed.sort_by_key(|s| std::cmp::Reverse(s.flush_lsn));
        let counted = listed.get(..needed).unwrap_or_default();
        let flushed = counted.last().map_or(0, |s| s.flush_lsn);
        let lag = counted
            .iter()
            .map(|s| s.flush_lag_ms.unwrap_or(0))
            .max()
            .unwrap_or(0);
        (flushed, true, lag)
    }

    fn fresh_at(&self, q: &Quorum, now: Mono) -> bool {
        self.mode.needed().is_some()
            && q.last_read.is_some_and(|at| {
                now.as_duration().saturating_sub(at.as_duration()) <= QUORUM_FRESH
            })
            && q.streaming
            && q.lag_ms <= MAX_FLUSH_LAG_MS
    }

    /// The quorum is fresh now.
    pub fn fresh(&self) -> bool {
        self.fresh_at(&self.lock(), self.clock.monotonic())
    }

    /// Time of the last successful replication read.
    pub fn last_read(&self) -> Option<Mono> {
        self.lock().last_read
    }

    /// The current poll period: [`POLL_WAITING`] while a waiter's LSN is not flushed yet.
    pub fn poll_interval(&self) -> Duration {
        let q = self.lock();
        if q.waiting.iter().any(|lsn| *lsn > q.flushed) {
            POLL_WAITING
        } else {
            POLL_IDLE
        }
    }

    /// Polls until shutdown.
    pub async fn run(self: Arc<Self>, sd: Shutdown) {
        self.run_with(sd, |_| {}).await;
    }

    /// Polls until shutdown, calling `after_poll` after each read.
    pub async fn run_with(self: Arc<Self>, sd: Shutdown, mut after_poll: impl FnMut(&Arc<Gate>)) {
        while !sd.is_set() {
            let polled_at = self.clock.monotonic();
            self.poll_once().await;
            after_poll(&self);
            loop {
                let next = polled_at
                    .checked_add(self.poll_interval())
                    .unwrap_or(polled_at);
                let waiter = self.waiter.notified();
                tokio::select! {
                    () = self.clock.sleep_until(next) => break,
                    () = waiter => {}
                    () = sd.wait() => return,
                }
            }
        }
    }

    fn unregister(&self, lsn: u64) {
        let mut q = self.lock();
        if let Some(i) = q.waiting.iter().position(|w| *w == lsn) {
            q.waiting.swap_remove(i);
        }
    }

    async fn wait_lsn(&self, lsn: u64) -> Result<(), Error> {
        let mut registered = false;
        let out = loop {
            let polled = self.polled.notified();
            tokio::pin!(polled);
            polled.as_mut().enable();
            let now = self.clock.monotonic();
            let stale_at = {
                let mut q = self.lock();
                if !self.fresh_at(&q, now) {
                    break Err(Error::new(
                        ErrorCode::QuorumLost,
                        "replication quorum is stale; no async fallback",
                    ));
                }
                if q.flushed >= lsn {
                    break Ok(());
                }
                if !registered {
                    q.waiting.push(lsn);
                    registered = true;
                    self.waiter.notify_one();
                }
                q.last_read
                    .and_then(|at| at.checked_add(QUORUM_FRESH + Duration::from_micros(1)))
                    .unwrap_or(now)
            };
            tokio::select! {
                () = polled => {}
                () = self.clock.sleep_until(stale_at) => {}
            }
        };
        if registered {
            self.unregister(lsn);
        }
        out
    }
}

impl AckGate for Gate {
    fn wait(&self, lsn: u64) -> BoxFut<'_, ()> {
        Box::pin(self.wait_lsn(lsn))
    }
}

/// The registered worker: the configured `db.sync_mode` on `db.sync_standbys` (from `AppState`)
/// through `AppState.mon`; fills the `ack` slot on the first fresh read.
pub fn spawn(s: &AppState, sd: Shutdown) -> JoinHandle<()> {
    let gate = Arc::new(Gate::new(
        s.mon.clone(),
        s.clock.clone(),
        s.ready.clone(),
        s.sync_mode().into(),
        s.sync_standbys().to_vec(),
    ));
    let state = s.clone();
    let stop = sd.clone();
    supervise(s, sd, "ack_gate", move |health| {
        let (gate, s, sd) = (gate.clone(), state.clone(), stop.clone());
        let mut filled = false;
        async move {
            gate.run_with(sd, move |g| {
                if !filled && g.fresh() {
                    filled = s.set_ack(g.clone());
                }
                health.clean_tick();
            })
            .await;
        }
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn at(ms: u64) -> Mono {
        Mono::from_duration(Duration::from_millis(ms))
    }

    fn lost() -> Error {
        Error::new(ErrorCode::Internal, "error communicating with database")
    }

    fn refused(left: u64) -> Error {
        Error::new(
            ErrorCode::Internal,
            format!("{RECONNECTING}, next attempt in {left} ms"),
        )
    }

    #[test]
    fn failures_log_first_failure_real_attempts_and_recovery_once() {
        let mut f = Failures::default();
        assert_eq!(f.ok(at(0)), None, "no line while healthy");
        assert!(f.failed(&lost(), at(100)).is_some(), "the first failure");
        for t in [200, 300] {
            assert_eq!(
                f.failed(&refused(50), at(t)),
                None,
                "a refusal in the window"
            );
        }
        assert!(
            f.failed(&lost(), at(400)).is_some(),
            "a real attempt failed"
        );
        assert_eq!(f.failed(&refused(300), at(500)), None);
        assert_eq!(
            f.ok(at(1_350)).as_deref(),
            Some("toolaah-core-bin: ack_gate: replication read recovered after 1250 ms")
        );
        assert_eq!(f.ok(at(1_450)), None, "recovery is logged once");
        assert!(
            f.failed(&refused(200), at(2_000)).is_some(),
            "the first failure of a new run is logged"
        );
    }
}
