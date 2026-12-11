//! U1.24 M12 re-allot after a save COMMIT: the operation behind `AllocService::reallot`
//! (03-hld-modules §2 M12; 04-lld/00-contracts-db-ledger.md §3; 04-lld/01-budgets-core.md row M12).
//!
//! Flow of [`Reallot::reallot`]:
//! 1. Record `start` from the [`Clock`] port and read a [`Snapshot`] through [`ReallotStore`].
//! 2. Version gate: a snapshot newer than the requested version means a later re-allot
//!    supersedes this one, and the same version already `DONE` is an outbox redelivery; both
//!    return `Ok(())` with no solve and no write. A snapshot older than the requested version
//!    returns `VERSION_STALE`.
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
//! The outbox worker (U2.02) owns pickup of the `reallot` row, per-trade coalescing (latest
//! version wins), the reserved solver permit and `spawn_blocking`, and the SSE publish.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1), as in toolaah-ports.
#![allow(clippy::result_large_err)]

use std::cmp::Ordering;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use toolaah_ports::{
    AllocEngine, Clock, Error, ErrorCode, Mono, Plan, ReallotState, SolveErr, SolveInput,
};
use toolaah_types::{AllocationId, BarId, TradeId, Version};

use crate::bar_cap::{CapHit, CapLog, NARROW_BY_LOT, StderrCapLog};

/// A re-solve is allowed only while elapsed is below this (04-lld/00-contracts-db-ledger.md §3).
const RESOLVE_CAP: Duration = Duration::from_millis(1500);
/// Hard limit; at or past it the call returns `DEADLINE` before `apply` (04-lld/01-budgets-core.md M12).
const HARD_CAP: Duration = Duration::from_secs(3);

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
            if let Some(hit) = snap.bar_cap {
                self.cap_log.cap_hit(hit);
            }
            let solved = self
                .engine
                .solve(&snap.input)
                .map_err(|e| solve_error(e, snap.bar_cap))?;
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
                ApplyOutcome::Applied => return Ok(()),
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
