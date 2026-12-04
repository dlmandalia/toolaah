//! CR-041 M11 entry: pins, then FIFO, then least excess, as one solve (FR-18, FR-82..84;
//! 03-hld-modules §2 M11; 04-lld/01-budgets-pure M11).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use arrayvec::ArrayVec;
use bumpalo::Bump;
use toolaah_ports::{AllocEngine, Plan, PlanLine, SolveBar, SolveErr, SolveInput};

use crate::fifo::fifo_order;
use crate::least_excess::least_excess;
use crate::pins::split_pins;

/// Arena size the engine keeps and reuses per call (04-lld/01-budgets-pure M11).
const ARENA_BYTES: usize = 8 * 1024 * 1024;

/// Solves `input` into a bar-to-trade plan (FR-18, FR-82..84; 03-hld-modules §2 M11
/// `solve(input)->plan`; 04-lld/01-budgets-pure M11).
///
/// Runs `split_pins`, then reads `cancel` (Relaxed) and gives `Deadline` when it is set, then
/// fills each open trade in `fifo_order` with `least_excess` over the bars still free. The
/// plan holds the kept pins first, in pin order, then each trade's bars in FIFO order. Any
/// error (`TooMany`, `Infeasible`, `Deadline`) is returned unchanged and no partial plan is
/// given. Every intermediate lives in `bump` or an `ArrayVec`; the returned `Plan.lines` is
/// the only heap allocation.
pub fn solve(input: &SolveInput, cancel: &AtomicBool, bump: &Bump) -> Result<Plan, SolveErr> {
    let split = split_pins(input, bump)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(SolveErr::Deadline);
    }
    let order = fifo_order(split.open_trades, bump);

    let mut free: ArrayVec<SolveBar, 128> = ArrayVec::new();
    free.try_extend_from_slice(split.free_bars).map_err(|_| {
        SolveErr::TooMany(u32::try_from(split.free_bars.len()).map_or(u32::MAX, u32::from))
    })?;

    // Each bar goes to at most one line, so this never grows.
    let mut lines = Vec::with_capacity(split.kept.len() + split.free_bars.len());
    lines.extend_from_slice(split.kept);
    for t in order {
        let chosen = least_excess(t.qty, &free, cancel, bump)?;
        lines.extend(chosen.bars.iter().map(|&id| PlanLine::new(id, t.id, false)));
        free.retain(|b| !chosen.bars.contains(&b.id));
    }

    let mut plan = Plan::default();
    plan.lines = lines;
    Ok(plan)
}

/// M11 engine behind the `AllocEngine` port (FR-18, FR-82..84; 03-hld-modules §2 M11;
/// 04-lld/01-budgets-pure M11).
///
/// Owns one 8 MB `Bump`, reset at the start of every call. The mutex keeps the arena to one
/// caller at a time. The port has no cancel flag, so each call runs with a clear one; the
/// watchdog path uses the free `solve`.
#[derive(Debug)]
pub struct Solver {
    bump: Mutex<Bump>,
}

impl Solver {
    /// Builds an engine with its 8 MB arena (04-lld/01-budgets-pure M11).
    #[must_use]
    pub fn new() -> Self {
        Self {
            bump: Mutex::new(Bump::with_capacity(ARENA_BYTES)),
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
        // A poisoned arena is still usable: it is reset before use.
        let mut bump = self.bump.lock().unwrap_or_else(PoisonError::into_inner);
        bump.reset();
        solve(input, &AtomicBool::new(false), &bump)
    }
}
