//! U1.24 M12 re-allot after a save COMMIT: the operation behind `AllocService::reallot`
//! (03-hld-modules §2 M12; 04-lld/00-contracts-db-ledger.md §3; 04-lld/01-budgets-core.md row M12).
//!
//! Flow of [`Reallot::reallot`]:
//! 1. Record `start` from the [`Clock`] port and read a [`Snapshot`] through [`ReallotStore`].
//! 2. Version gate: a snapshot newer than the requested version means a later re-allot
//!    supersedes this one, and the same version already `DONE` is an outbox redelivery; both
//!    return `Ok(())` with no solve and no write. A snapshot older than the requested version
//!    returns `VERSION_STALE`. Then the FR-124 skip (CR-189): a sale whose snapshot
//!    `sale_promised_date` is not due on `Clock::today_ist` by [`crate::future_gate::is_due`]
//!    (promised after today, or HOLD) returns `Ok(())` with no solve and no write, so its
//!    allocations stay as they are. A buy and a due sale go on to step 3.
//! 3. M11 solves inline. At elapsed >= 3 s the call returns `DEADLINE` before `apply`, as
//!    `DEADLINE` is allowed only before BEGIN (04-lld/00-contracts-api.md).
//! 4. [`ReallotStore::apply`] runs its own transaction in the total lock order: it re-checks every
//!    row version in the [`ReadSet`], and only if all match replaces the trade's live non-pinned
//!    allocations with the plan, sets `reallot_state = DONE`, bumps the trade version/ETag and
//!    commits. It returns [`ApplyOutcome::Stale`] with nothing written when a version changed,
//!    and a typed error with nothing committed when the write fails.
//! 5. On `Stale` with elapsed < 1.5 s the flow re-runs from step 1 exactly once (fresh snapshot,
//!    gate again); otherwise it returns `VERSION_STALE` (409). So at most two solves and two
//!    `apply` calls run per invocation, and every `Err` leaves storage unchanged (`PENDING`).
//!
//! CR-179 (D-659) stamps: inside a [`with_stamps`] scope (a `tokio::task_local!`, so no port,
//! contract or constructor changes), each call records on its own [`Clock`] `t_solve0` just before
//! `engine.solve`, `t_solve1` just after `solve` returns `Ok` (before `apply`) and `t_alloc_commit`
//! when `apply` returns `Applied`. Each attempt starts with empty stamps, so on the one `Stale`
//! re-run the second attempt's stamps replace the first's and the order holds; a version-gate `Ok`
//! and an FR-124 skip record none. With no scope set, recording does nothing. Stamps never change the result, the
//! errors or the 3 s / 1.5 s caps. `PgAllocService::reallot` awaits [`Reallot::reallot`] directly,
//! so a scope around `AllocService::reallot` sees these stamps (core-bin `workers/reallot.rs`).
//!
//! The outbox worker (U2.02) owns pickup of the `reallot` row, per-trade coalescing (latest
//! version wins), the reserved solver permit and `spawn_blocking`, and the SSE publish.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1), as in toolaah-ports.
#![allow(clippy::result_large_err)]

use std::cell::Cell;
use std::cmp::Ordering;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use toolaah_ports::{
    AllocEngine, Clock, Error, ErrorCode, IstDate, Mono, Plan, ReallotState, SolveErr, SolveInput,
};
use toolaah_types::{AllocationId, BarId, TradeId, Version};

use crate::bar_cap::{CapHit, CapLog, NARROW_BY_LOT, StderrCapLog};
use crate::future_gate::is_due;

/// A re-solve is allowed only while elapsed is below this (04-lld/00-contracts-db-ledger.md §3).
const RESOLVE_CAP: Duration = Duration::from_millis(1500);
/// Hard limit; at or past it the call returns `DEADLINE` before `apply` (04-lld/01-budgets-core.md M12).
const HARD_CAP: Duration = Duration::from_secs(3);

/// The M12 points one scoped re-allot call reached (CR-179); each is `None` when not reached.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReallotStamps {
    /// Just before `engine.solve`.
    pub t_solve0: Option<Mono>,
    /// Just after `solve` returned `Ok`, before `apply`.
    pub t_solve1: Option<Mono>,
    /// `apply` returned `Applied`.
    pub t_alloc_commit: Option<Mono>,
}

tokio::task_local! {
    static STAMPS: Cell<ReallotStamps>;
}

/// Runs `fut` with a fresh stamp scope; its output and the stamps the last attempt of a
/// [`Reallot::reallot`] inside it recorded.
pub async fn with_stamps<F: Future>(fut: F) -> (F::Output, ReallotStamps) {
    STAMPS
        .scope(Cell::new(ReallotStamps::default()), async move {
            let out = fut.await;
            (out, STAMPS.with(Cell::get))
        })
        .await
}

/// Applies `set` to the scope's stamps; nothing with no scope.
fn stamp(set: impl FnOnce(&mut ReallotStamps)) {
    let _ = STAMPS.try_with(|cell| {
        let mut stamps = cell.get();
        set(&mut stamps);
        cell.set(stamps);
    });
}

/// A row whose version the snapshot read (sql/0003 `trade`, `bar`, `allocation`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowRef {
    /// A `trade` row.
    Trade(TradeId),
    /// A `bar` row.
    Bar(BarId),
    /// An `allocation` row.
    Allocation(AllocationId),
}

/// Row versions a snapshot read; opaque to [`Reallot`], re-checked by [`ReallotStore::apply`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadSet {
    /// Each row read and the version it had.
    pub rows: Vec<(RowRef, Version)>,
}

/// What a re-allot reads before solving (04-lld/00-contracts-db-ledger.md §3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// Solver input for this trade's re-allot.
    pub input: SolveInput,
    /// The trade's current version.
    pub version: Version,
    /// The trade's current `reallot_state`.
    pub state: ReallotState,
    /// Versions of the trade and the allocations/bars read.
    pub read_set: ReadSet,
    /// `Some` when the M11 bar cap left free bars out of `input.bars` (CR-106, ADR-031 §4): a
    /// solve of this snapshot logs the hit and an infeasible one is the "narrow by lot" error.
    pub bar_cap: Option<CapHit>,
    /// FR-124 (CR-189): `Some` for a sell trade, holding its `promised_date` (`None` inside is
    /// HOLD); `None` for a buy, which re-allots whatever its date.
    pub sale_promised_date: Option<Option<IstDate>>,
}

/// Result of [`ReallotStore::apply`] when its transaction did not fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// Plan, `DONE` and the version bump committed together.
    Applied,
    /// A version in the read set changed; nothing was written.
    Stale,
}

/// Storage seam a DB-backed store implements later; no `sqlx` type or `Tx` handle crosses it.
pub trait ReallotStore: Send + Sync {
    /// Reads the snapshot for `trade_id`; `NOT_FOUND` if the trade is unknown.
    fn snapshot(&self, trade_id: TradeId) -> impl Future<Output = Result<Snapshot, Error>> + Send;

    /// In one transaction of its own, in the total lock order: re-checks every version in
    /// `read_set`; if all match, replaces the trade's live non-pinned allocations with `plan`,
    /// sets `reallot_state = DONE`, bumps the trade version/ETag and commits (`Applied`).
    /// Returns `Stale` with nothing written when a version changed, or a typed error such as
    /// `BAR_ALLOCATED` / `RELEASED_LOCKED` with nothing committed.
    fn apply(
        &self,
        trade_id: TradeId,
        version: Version,
        read_set: &ReadSet,
        plan: &Plan,
    ) -> impl Future<Output = Result<ApplyOutcome, Error>> + Send;
}

/// The M12 re-allot operation over a store, the M11 solver and the clock port.
pub struct Reallot<S, E, C> {
    store: S,
    engine: E,
    clock: C,
    /// Where a capped snapshot's hit is logged (CR-106).
    cap_log: Arc<dyn CapLog>,
}

impl<S, E, C> Reallot<S, E, C>
where
    S: ReallotStore,
    E: AllocEngine,
    C: Clock,
{
    /// Builds the operation from its store, solver and clock.
    pub fn new(store: S, engine: E, clock: C) -> Reallot<S, E, C> {
        Reallot {
            store,
            engine,
            clock,
            cap_log: Arc::new(StderrCapLog),
        }
    }

    /// Logs bar cap hits to `log` instead of stderr (CR-106).
    pub fn with_cap_log(self, log: Arc<dyn CapLog>) -> Self {
        Reallot {
            cap_log: log,
            ..self
        }
    }

    /// Re-allots `trade_id` after the save that produced `version`; latest version wins
    /// (03-hld-modules §2 M12 `AllocService::reallot`).
    pub async fn reallot(&self, trade_id: TradeId, version: Version) -> Result<(), Error> {
        let start = self.clock.monotonic();
        let mut resolved = false;
        loop {
            stamp(|s| *s = ReallotStamps::default());
            let snap = self.store.snapshot(trade_id).await?;
            match snap.version.cmp(&version) {
                Ordering::Greater => return Ok(()),
                Ordering::Equal if snap.state == ReallotState::Done => return Ok(()),
                Ordering::Equal => {}
                Ordering::Less => {
                    return Err(Error::new(
                        ErrorCode::VersionStale,
                        "re-allot snapshot is older than the saved version",
                    ));
                }
            }
            if let Some(promised) = snap.sale_promised_date
                && !is_due(promised, self.clock.today_ist())
            {
                return Ok(());
            }
            if let Some(hit) = snap.bar_cap {
                self.cap_log.cap_hit(hit);
            }
            let t_solve0 = self.clock.monotonic();
            stamp(|s| s.t_solve0 = Some(t_solve0));
            let solved = self
                .engine
                .solve(&snap.input)
                .map_err(|e| solve_error(e, snap.bar_cap))?;
            let t_solve1 = self.clock.monotonic();
            stamp(|s| s.t_solve1 = Some(t_solve1));
            if self.elapsed(start) >= HARD_CAP {
                return Err(Error::new(
                    ErrorCode::Deadline,
                    "re-allot passed its 3 s limit before apply",
                ));
            }
            // M12 budget: the plan is copied into one Vec sized once.
            let mut lines = Vec::with_capacity(solved.lines.len());
            lines.extend_from_slice(&solved.lines);
            let mut plan = Plan::default();
            plan.lines = lines;
            match self
                .store
                .apply(trade_id, snap.version, &snap.read_set, &plan)
                .await?
            {
                ApplyOutcome::Applied => {
                    let t_alloc_commit = self.clock.monotonic();
                    stamp(|s| s.t_alloc_commit = Some(t_alloc_commit));
                    return Ok(());
                }
                ApplyOutcome::Stale if !resolved && self.elapsed(start) < RESOLVE_CAP => {
                    resolved = true;
                }
                ApplyOutcome::Stale => {
                    return Err(Error::new(
                        ErrorCode::VersionStale,
                        "re-allot rows changed during apply",
                    ));
                }
            }
        }
    }

    /// Monotonic time since `start`.
    fn elapsed(&self, start: Mono) -> Duration {
        self.clock
            .monotonic()
            .as_duration()
            .saturating_sub(start.as_duration())
    }
}

/// Maps an M11 solver failure to a typed port error; an infeasible solve after a bar cap hit is
/// "narrow by lot" (CR-106, ADR-031 §4).
fn solve_error(e: SolveErr, bar_cap: Option<CapHit>) -> Error {
    match e {
        SolveErr::Infeasible if bar_cap.is_some() => {
            Error::new(ErrorCode::Validation, NARROW_BY_LOT)
        }
        SolveErr::Infeasible => Error::new(
            ErrorCode::Validation,
            "re-allot infeasible: no plan satisfies the pins and quantities",
        ),
        SolveErr::TooMany(n) => Error::new(
            ErrorCode::Validation,
            format!("re-allot has too many bars for the solver: {n}"),
        ),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use toolaah_clock::{FakeClock, UtcTime};

    use super::*;

    const STEP: Duration = Duration::from_millis(10);

    /// A store whose snapshot is at `version`/`state` and whose `apply` answers from `script`
    /// (then `Applied`); each call moves the clock by [`STEP`].
    struct Store {
        clock: FakeClock,
        version: Version,
        state: ReallotState,
        script: Mutex<VecDeque<ApplyOutcome>>,
    }

    impl ReallotStore for Store {
        async fn snapshot(&self, _trade_id: TradeId) -> Result<Snapshot, Error> {
            self.clock.advance(STEP);
            Ok(Snapshot {
                input: SolveInput::default(),
                version: self.version,
                state: self.state,
                read_set: ReadSet::default(),
                bar_cap: None,
                sale_promised_date: None,
            })
        }

        async fn apply(
            &self,
            _trade_id: TradeId,
            _version: Version,
            _read_set: &ReadSet,
            _plan: &Plan,
        ) -> Result<ApplyOutcome, Error> {
            self.clock.advance(STEP);
            let next = self.script.lock().unwrap().pop_front();
            Ok(next.unwrap_or(ApplyOutcome::Applied))
        }
    }

    /// A solver that costs [`STEP`] and returns an empty plan.
    struct Engine(FakeClock);

    impl AllocEngine for Engine {
        fn solve(&self, _input: &SolveInput) -> Result<Plan, SolveErr> {
            self.0.advance(STEP);
            Ok(Plan::default())
        }
    }

    fn op(
        state: ReallotState,
        script: &[ApplyOutcome],
    ) -> (Reallot<Store, Engine, FakeClock>, FakeClock) {
        let clock = FakeClock::new(UtcTime::from_unix_micros(0));
        let store = Store {
            clock: clock.clone(),
            version: Version::new(3),
            state,
            script: Mutex::new(script.iter().copied().collect()),
        };
        let op = Reallot::new(store, Engine(clock.clone()), clock.clone());
        (op, clock)
    }

    #[tokio::test]
    async fn scoped_call_records_solve_and_commit_in_order() {
        let (op, _) = op(ReallotState::Pending, &[]);
        let (got, s) = with_stamps(op.reallot(TradeId::new(1), Version::new(3))).await;
        assert_eq!(got, Ok(()));
        let (s0, s1, c) = (
            s.t_solve0.unwrap(),
            s.t_solve1.unwrap(),
            s.t_alloc_commit.unwrap(),
        );
        assert!(s0 <= s1 && s1 <= c, "{s:?}");
        assert_eq!(
            s1.as_duration() - s0.as_duration(),
            STEP,
            "the solve's cost"
        );
    }

    #[tokio::test]
    async fn stale_rerun_stamps_replace_the_first_attempt() {
        let (op, _) = op(ReallotState::Pending, &[ApplyOutcome::Stale]);
        let (got, s) = with_stamps(op.reallot(TradeId::new(1), Version::new(3))).await;
        assert_eq!(got, Ok(()));
        // Attempt 1: snapshot 10, solve 10..20, apply 30 (Stale); attempt 2: snapshot 40,
        // solve 40..50, apply 60.
        let ms = |m: Option<Mono>| m.map(|m| m.as_duration().as_millis());
        assert_eq!(
            (ms(s.t_solve0), ms(s.t_solve1), ms(s.t_alloc_commit)),
            (Some(40), Some(50), Some(60))
        );
    }

    #[tokio::test]
    async fn version_gate_ok_records_none() {
        let (op, _) = op(ReallotState::Done, &[]);
        let (got, s) = with_stamps(op.reallot(TradeId::new(1), Version::new(3))).await;
        assert_eq!(got, Ok(()));
        assert_eq!(s, ReallotStamps::default());
        let (got, s) = with_stamps(op.reallot(TradeId::new(1), Version::new(2))).await;
        assert_eq!(got, Ok(()), "a newer snapshot supersedes");
        assert_eq!(s, ReallotStamps::default());
    }

    #[tokio::test]
    async fn failed_call_keeps_the_points_reached() {
        let (op, _) = op(
            ReallotState::Pending,
            &[ApplyOutcome::Stale, ApplyOutcome::Stale],
        );
        let (got, s) = with_stamps(op.reallot(TradeId::new(1), Version::new(3))).await;
        assert_eq!(got.err().map(|e| e.code), Some(ErrorCode::VersionStale));
        assert!(s.t_solve0.is_some() && s.t_solve1.is_some());
        assert_eq!(s.t_alloc_commit, None);
    }

    #[tokio::test]
    async fn unscoped_call_is_unchanged() {
        let (op, clock) = op(ReallotState::Pending, &[]);
        assert_eq!(op.reallot(TradeId::new(1), Version::new(3)).await, Ok(()));
        assert_eq!(clock.monotonic().as_duration(), STEP * 3);
        let err = op.reallot(TradeId::new(1), Version::new(4)).await.err();
        assert_eq!(
            err.map(|e| e.code),
            Some(ErrorCode::VersionStale),
            "a snapshot older than the request"
        );
    }
}
