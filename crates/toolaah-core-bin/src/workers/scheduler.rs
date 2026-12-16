//! ORDER: 50
//! Worker `scheduler`: timed jobs (04-lld/02-w2-core-bin §2 `scheduler`).
//!
//! - **Trigger.** `Clock::sleep_until` only; IST dates from `Clock::today_ist`.
//! - **DB class.** writes, inside the jobs it calls.
//! - **Concurrency.** 1: jobs run one after another.
//! - **Contract.** Fires the 21:00 IST daily digest (M21 U1.48 `digest::run_pass`, which queues at
//!   most one per IST day), the premium reminders pass (M21 U1.47 `PremiumReminder::run_pass`), the
//!   nightly recon at [`RECON_AT_IST`] at most once per IST day (`Recon::nightly`) and asset GC
//!   every 24 h (A10) through the optional [`AssetGc`] hook. No job's rules are re-implemented here.
//!   After a late wake each job runs once and its next slot is counted from now, so missed slots are
//!   never replayed in a burst.
//! - **Reminder timing (CR-168, D-648).** The reminders pass runs at loop start, then at the earlier
//!   of the pass's `PassOutcome::next_wake` (the next trade to fall due) and [`REMINDER_EVERY`]
//!   (60 s) from now; a failed pass re-arms at [`REMINDER_EVERY`]. So a trade's one reminder
//!   (FR-72) is queued no later than N+1 min after it started waiting, and a trade that falls due
//!   between passes is reminded at its due time. The pass's `reminded` check stays the only guard
//!   against a second row, also across a restart.
//!
//! The registered [`spawn`] runs the premium reminders on CR-137's `PgAwaitingPremium` (the
//! `PgDb::reads()` pool) when the state has a `PgDb` and the `Settings` and `Outbox` slots (CR-145),
//! and the recon when the `Recon` slot is set. `PgAwaitingPremium` reads outside the pass's txn and
//! trusts its `reminded` flag; that is safe because the scheduler is a single worker that runs its
//! jobs one after another, so two reminders passes never overlap. Still `None`: the digest, as no
//! Postgres `DigestSource` exists (each loop start logs "digest: no source yet"), and asset GC, which
//! has no owner (A10; each 24 h logs "asset gc: no owner yet"). See evidence/CR-145/defects.md.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::sync::Arc;
use std::time::Duration;

use tokio::task::JoinHandle;
use toolaah_clock::{Clock, IstDate, Mono};
use toolaah_outbox::digest::{self, DigestSource, IST_OFFSET_MINUTES};
use toolaah_outbox::scheduler::PremiumReminder;
use toolaah_ports::{Outbox, Recon};

use super::outbox::supervise;
use crate::state::{AppState, BoxFut, Shutdown};

/// Longest gap between reminder passes (CR-168: at most 60 s, so N+1 min; 04-lld/02-w2-core-bin
/// §2 `scheduler`).
pub const REMINDER_EVERY: Duration = Duration::from_secs(60);
/// Asset GC period (A10).
pub const ASSET_GC_EVERY: Duration = Duration::from_secs(24 * 3600);
/// Nightly recon time, IST `(hour, minute)`.
pub const RECON_AT_IST: (u32, u32) = (23, 30);
/// Retry delay after a failed digest pass.
pub const DIGEST_RETRY: Duration = Duration::from_secs(60);

const MICROS_PER_DAY: i128 = 86_400_000_000;

/// The A10 asset GC entry point; its owner (M17/M28) is not named on this base.
pub trait AssetGc: Send + Sync {
    /// One GC run; the assets removed.
    fn run(&self) -> BoxFut<'_, u64>;
}

/// What the 21:00 digest pass needs besides `AppState`.
pub struct DigestJob {
    /// The M21 queue as the `Outbox` port.
    pub outbox: Arc<dyn Outbox>,
    /// The day's figures.
    pub source: Arc<dyn DigestSource>,
    /// LKS Bullion group id (site config).
    pub group_id: String,
}

/// The jobs the scheduler runs; `None` skips a job.
pub struct Jobs {
    /// 21:00 IST digest.
    pub digest: Option<DigestJob>,
    /// FR-72 premium reminders, at each trade's due time and at least every 60 s.
    pub reminders: Option<Arc<PremiumReminder>>,
    /// Nightly recon.
    pub recon: Option<Arc<dyn Recon>>,
    /// 24 h asset GC hook; `None` logs "asset gc: no owner yet" and skips.
    pub asset_gc: Option<Arc<dyn AssetGc>>,
}

impl Jobs {
    /// What `AppState` provides: `reminders` on `PgAwaitingPremium` over `PgDb::reads()` when the
    /// state has a `PgDb` and the `Settings` and `Outbox` slots (it reads outside the pass's txn,
    /// safe as this single worker never overlaps two passes), and the `Recon` slot. `digest` (no
    /// Postgres `DigestSource`) and `asset_gc` (no owner, A10) stay `None`
    /// (evidence/CR-145/defects.md).
    pub fn from_state(s: &AppState) -> Jobs {
        Jobs {
            digest: None,
            reminders: reminders(s),
            recon: s.ports.recon.clone(),
            asset_gc: None,
        }
    }
}

/// The premium reminder pass on the state's `PgDb`, `Settings` and `Outbox`; `None` without any.
fn reminders(s: &AppState) -> Option<Arc<PremiumReminder>> {
    #[cfg(feature = "postgres")]
    if let (Some(pg), Some(settings), Some(outbox)) = (&s.pg, &s.ports.settings, &s.ports.outbox) {
        let source = toolaah_outbox::pg::PgAwaitingPremium::new(pg.reads().clone());
        return Some(Arc::new(PremiumReminder::new(
            s.db.clone(),
            settings.clone(),
            outbox.clone(),
            s.clock.clone(),
            Arc::new(source),
        )));
    }
    #[cfg(not(feature = "postgres"))]
    let _ = s;
    None
}

/// `at` plus `d`, saturating at `at`.
fn after(at: Mono, d: Duration) -> Mono {
    at.checked_add(d).unwrap_or(at)
}

/// The next IST `(hour, minute)` strictly after now, as a monotonic deadline.
pub fn next_ist(clock: &dyn Clock, (hour, minute): (u32, u32)) -> Mono {
    let offset = i128::from(IST_OFFSET_MINUTES) * 60_000_000;
    let ist = i128::from(clock.now_utc().unix_micros()) + offset;
    let mut target = ist.div_euclid(MICROS_PER_DAY) * MICROS_PER_DAY
        + i128::from(hour * 60 + minute) * 60_000_000;
    if target <= ist {
        target += MICROS_PER_DAY;
    }
    let wait = u64::try_from(target - ist).unwrap_or(0);
    after(clock.monotonic(), Duration::from_micros(wait))
}

/// The registered worker: [`Jobs::from_state`].
pub fn spawn(s: &AppState, sd: Shutdown) -> JoinHandle<()> {
    spawn_with(s, sd, Jobs::from_state(s))
}

/// The scheduler loop over `jobs`, under `supervise`.
pub fn spawn_with(s: &AppState, sd: Shutdown, jobs: Jobs) -> JoinHandle<()> {
    let jobs = Arc::new(jobs);
    let state = s.clone();
    let stop = sd.clone();
    supervise(s, sd, "scheduler", move |health| {
        let (s, jobs, sd) = (state.clone(), jobs.clone(), stop.clone());
        async move {
            if jobs.digest.is_none() {
                eprintln!("toolaah-core-bin: scheduler: digest: no source yet");
            }
            let clock = &*s.clock;
            let start = clock.monotonic();
            let mut digest_at = jobs.digest.as_ref().map(|_| start);
            let mut reminders_at = jobs.reminders.as_ref().map(|_| start);
            let mut recon_at = jobs.recon.as_ref().map(|_| next_ist(clock, RECON_AT_IST));
            let mut gc_at = after(start, ASSET_GC_EVERY);
            let mut recon_day: Option<IstDate> = None;
            loop {
                let wake = [digest_at, reminders_at, recon_at]
                    .into_iter()
                    .flatten()
                    .fold(gc_at, Mono::min);
                tokio::select! {
                    () = clock.sleep_until(wake) => {}
                    () = sd.wait() => return,
                }
                let now = clock.monotonic();
                if let (Some(at), Some(job)) = (digest_at, &jobs.digest)
                    && at <= now
                {
                    let pass =
                        digest::run_pass(clock, &*s.db, &*job.outbox, &*job.source, &job.group_id)
                            .await;
                    digest_at = Some(match pass {
                        Ok(p) => after(now, p.wait),
                        Err(e) => {
                            eprintln!("toolaah-core-bin: scheduler: digest failed: {e}");
                            after(now, DIGEST_RETRY)
                        }
                    });
                }
                if let (Some(at), Some(job)) = (reminders_at, &jobs.reminders)
                    && at <= now
                {
                    let every = after(now, REMINDER_EVERY);
                    reminders_at = Some(match job.run_pass().await {
                        Ok(pass) => pass.next_wake.map_or(every, |due| due.min(every)),
                        Err(e) => {
                            eprintln!("toolaah-core-bin: scheduler: reminders failed: {e}");
                            every
                        }
                    });
                }
                if let (Some(at), Some(recon)) = (recon_at, &jobs.recon)
                    && at <= now
                {
                    let today = clock.today_ist();
                    if recon_day != Some(today) {
                        recon_day = Some(today);
                        if let Err(e) = recon.nightly().await {
                            eprintln!("toolaah-core-bin: scheduler: nightly recon failed: {e}");
                        }
                    }
                    recon_at = Some(next_ist(clock, RECON_AT_IST));
                }
                if gc_at <= now {
                    match &jobs.asset_gc {
                        Some(gc) => {
                            if let Err(e) = gc.run().await {
                                eprintln!("toolaah-core-bin: scheduler: asset gc failed: {e}");
                            }
                        }
                        None => eprintln!("toolaah-core-bin: scheduler: asset gc: no owner yet"),
                    }
                    gc_at = after(now, ASSET_GC_EVERY);
                }
                health.clean_tick();
            }
        }
    })
}
