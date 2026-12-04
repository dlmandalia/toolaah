//! CR-041 M11 entry: pins, then FIFO, then least excess, as one solve (FR-18, FR-82..84;
//! 03-hld-modules §2 M11; 04-lld/01-budgets-pure M11; ADR-012-m11).

use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};

use arrayvec::ArrayVec;
use bumpalo::Bump;
use toolaah_ports::{AllocEngine, Plan, PlanLine, SolveBar, SolveErr, SolveInput};

use crate::fifo::fifo_order;
use crate::least_excess::{Rebuild, Scratch, WORK_CAP, least_excess_in, with_scratch};
use crate::pins::split_pins;

/// Arena size the engine keeps and reuses per call (04-lld/01-budgets-pure M11).
const ARENA_BYTES: usize = 8 * 1024 * 1024;

/// Solves `input` into a bar-to-trade plan (FR-18, FR-82..84; 03-hld-modules §2 M11
/// `solve(input)->plan`; 04-lld/01-budgets-pure M11).
///
/// Runs `split_pins`, then fills each open trade in `fifo_order` with `least_excess` over the
/// bars still free. The plan holds the kept pins first, in pin order, then each trade's bars
/// in FIFO order. `Plan.needs_review` is set when the work cap tripped on any trade
/// (ADR-012-m11 item 3). Any error (`TooMany`, `Infeasible`) is returned unchanged and no
/// partial plan is given. `cancel` is never read. Every intermediate lives in `bump`, an
/// `ArrayVec` or this thread's reused DP scratch; the returned `Plan.lines` is the only heap
/// allocation once the scratch is warm.
pub fn solve(input: &SolveInput, _cancel: &AtomicBool, bump: &Bump) -> Result<Plan, SolveErr> {
    with_scratch(|scratch| solve_in(input, bump, scratch, WORK_CAP))
}

/// `solve` with the per-trade work cap chosen by the caller, on a fresh arena and this
/// thread's scratch. A seam for tests and the G7 bench only (CR-048 requirement 18g).
#[doc(hidden)]
pub fn solve_with(input: &SolveInput, cap: u64) -> Result<Plan, SolveErr> {
    let bump = Bump::new();
    with_scratch(|scratch| solve_in(input, &bump, scratch, cap))
}

/// `solve` on the caller's scratch and cap.
fn solve_in(
    input: &SolveInput,
    bump: &Bump,
    scratch: &mut Scratch,
    cap: u64,
) -> Result<Plan, SolveErr> {
    let split = split_pins(input, bump)?;
    let order = fifo_order(split.open_trades, bump);

    let mut free: ArrayVec<SolveBar, 128> = ArrayVec::new();
    free.try_extend_from_slice(split.free_bars).map_err(|_| {
        SolveErr::TooMany(u32::try_from(split.free_bars.len()).map_or(u32::MAX, u32::from))
    })?;

    // Each bar goes to at most one line, so this never grows.
    let mut lines = Vec::with_capacity(split.kept.len() + split.free_bars.len());
    lines.extend_from_slice(split.kept);
    let mut needs_review = false;
    for t in order {
        let chosen = least_excess_in(t.qty, &free, bump, scratch, cap, Rebuild::Auto)?;
        lines.extend(chosen.bars.iter().map(|&id| PlanLine::new(id, t.id, false)));
        free.retain(|b| !chosen.bars.contains(&b.id));
        needs_review |= chosen.needs_review;
    }

    let mut plan = Plan::default();
    plan.lines = lines;
    plan.needs_review = needs_review;
    Ok(plan)
}

/// M11 engine behind the `AllocEngine` port (FR-18, FR-82..84; 03-hld-modules §2 M11;
/// 04-lld/01-budgets-pure M11).
///
/// Owns one 8 MB `Bump`, reset at the start of every call, and next to it the DP scratch,
/// grown once and reused by every call (ADR-012-m11 item 5c). The mutex keeps both to one
/// caller at a time, so a process holds one scratch.
#[derive(Debug)]
pub struct Solver {
    arena: Mutex<(Bump, Scratch)>,
}

impl Solver {
    /// Builds an engine with its 8 MB arena and an empty scratch (04-lld/01-budgets-pure M11).
    #[must_use]
    pub fn new() -> Self {
        Self {
            arena: Mutex::new((Bump::with_capacity(ARENA_BYTES), Scratch::default())),
        }
    }
}

impl Default for Solver {
    fn default() -> Self {
        Self::new()
    }
}

impl AllocEngine for Solver {
    fn solve(&self, input: &SolveInput) -> Result<Plan, SolveErr> {
        // A poisoned arena is still usable: it is reset before use and the scratch is zeroed
        // per step.
        let mut arena = self.arena.lock().unwrap_or_else(PoisonError::into_inner);
        let (bump, scratch) = &mut *arena;
        bump.reset();
        solve_in(input, bump, scratch, WORK_CAP)
    }
}
