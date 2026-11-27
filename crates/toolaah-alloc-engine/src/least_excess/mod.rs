//! U1.21 least-excess bar search for one trade (FR-83; 03-hld-modules §2 M11;
//! 04-lld/01-budgets-pure M11).

use std::sync::atomic::{AtomicBool, Ordering};

use arrayvec::ArrayVec;
use bumpalo::Bump;
use toolaah_ports::{SolveBar, SolveErr};
use toolaah_types::{BarId, Qty};

/// Most bars one solve may take (04-lld/01-budgets-pure M11).
const MAX_BARS: usize = 100;
/// Search nodes between reads of the cancel flag (04-lld/01-budgets-pure M11).
const CHECK_EVERY: u32 = 1024;

/// The bars chosen for one trade and the excess they carry (FR-83).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeastExcess {
    /// Ids of the chosen bars, in input order, each at most once.
    pub bars: ArrayVec<BarId, 128>,
    /// Chosen total weight minus the trade quantity; never negative.
    pub excess: Qty,
}

/// Picks the free bars that cover `qty` with the least excess (FR-83, "minimise carried
/// excess"; 03-hld-modules §2 M11; 04-lld/01-budgets-pure M11).
///
/// The answer is the exact optimum over bars with positive weight. Ties go to fewer bars, then
/// to bars earlier in `bars`. The caller turns each chosen id into
/// `PlanLine::new(id, trade_id, false)` and removes the chosen bars before the next trade.
///
/// Checks, in order, before any search: more than 100 bars gives `TooMany(n)`; a set `cancel`
/// gives `Deadline`; `qty <= 0` gives no bars and zero excess; bars that cannot cover `qty`
/// give `Infeasible`. The search reads `cancel` (Relaxed) at least every 1,024 nodes and
/// returns `Deadline` at once when it is set, never a partial answer. Working tables live in
/// `bump` and are sized before the search; the search itself does not allocate.
pub fn least_excess(
    qty: Qty,
    bars: &[SolveBar],
    cancel: &AtomicBool,
    bump: &Bump,
) -> Result<LeastExcess, SolveErr> {
    if bars.len() > MAX_BARS {
        return Err(SolveErr::TooMany(
            u32::try_from(bars.len()).map_or(u32::MAX, u32::from),
        ));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(SolveErr::Deadline);
    }
    let need = i128::from(qty.e4());
    if need <= 0 {
        return Ok(LeastExcess {
            bars: ArrayVec::default(),
            excess: Qty::from_e4(0),
        });
    }

    // Positive-weight bars in input order, with the weight still to come from each one on.
    // Sums are i128: 100 weights of at most i64::MAX cannot overflow it.
    let positive = || bars.iter().filter(|b| b.weight.e4() > 0);
    let empty = Slot {
        id: BarId::new(0),
        weight: 0,
        rest: 0,
    };
    let slots = bump.alloc_slice_fill_copy(positive().count(), empty);
    for (slot, bar) in slots.iter_mut().zip(positive()) {
        slot.id = bar.id;
        slot.weight = i128::from(bar.weight.e4());
    }
    let mut rest = 0i128;
    for slot in slots.iter_mut().rev() {
        rest += slot.weight;
        slot.rest = rest;
    }
    if rest < need {
        return Err(SolveErr::Infeasible);
    }

    // Fewest bars any cover can use: the heaviest ones first. A zero-excess set of this size
    // found first cannot be beaten under the tie-break.
    let heaviest = bump.alloc_slice_fill_copy(slots.len(), 0i128);
    for (w, slot) in heaviest.iter_mut().zip(slots.iter()) {
        *w = slot.weight;
    }
    heaviest.sort_unstable_by(|a, b| b.cmp(a));
    let mut covered = 0i128;
    let mut min_count = 0usize;
    for w in heaviest.iter() {
        if covered >= need {
            break;
        }
        covered += w;
        min_count += 1;
    }

    let mut search = Search {
        slots,
        need,
        min_count,
        cancel,
        nodes: 0,
        best: None,
        done: false,
    };
    search.visit(0, 0, 0, 0)?;

    // The whole positive set covers `need`, so a finished search always has a best set.
    let (excess, _, picked) = search.best.ok_or(SolveErr::Infeasible)?;
    Ok(LeastExcess {
        bars: slots
            .iter()
            .enumerate()
            .filter(|&(at, _)| (picked >> at) & 1 == 1)
            .map(|(_, slot)| slot.id)
            .collect(),
        excess: Qty::from_e4(i64::try_from(excess).map_err(|_| SolveErr::Infeasible)?),
    })
}

/// One positive-weight bar in the search table.
#[derive(Clone, Copy, Debug)]
struct Slot {
    id: BarId,
    weight: i128,
    /// Total weight of this slot and every later one.
    rest: i128,
}

/// Depth-first branch-and-bound over the slots, include before exclude. That order visits
/// covers in ascending order of their input positions, so keeping only strictly better
/// (excess, count) keys applies the tie-break. A selection is a bit set over slot positions;
/// at most 100 slots fit in a `u128`.
struct Search<'a> {
    slots: &'a [Slot],
    need: i128,
    min_count: usize,
    cancel: &'a AtomicBool,
    nodes: u32,
    /// Best (excess, count, selection) so far.
    best: Option<(i128, usize, u128)>,
    done: bool,
}

impl Search<'_> {
    /// Decides slot `at` given the running total `sum` of the `count` bars in `picked`.
    fn visit(&mut self, at: usize, sum: i128, count: usize, picked: u128) -> Result<(), SolveErr> {
        self.nodes = self.nodes.wrapping_add(1);
        if self.nodes.is_multiple_of(CHECK_EVERY) && self.cancel.load(Ordering::Relaxed) {
            return Err(SolveErr::Deadline);
        }
        if sum >= self.need {
            // Covered: going deeper only adds weight.
            self.offer(sum - self.need, count, picked);
            return Ok(());
        }
        let Some(slot) = self.slots.get(at).copied() else {
            return Ok(());
        };
        if sum + slot.rest < self.need {
            return Ok(());
        }
        self.visit(at + 1, sum + slot.weight, count + 1, picked | (1 << at))?;
        if self.done {
            return Ok(());
        }
        self.visit(at + 1, sum, count, picked)
    }

    /// Keeps `picked` when it beats the best so far.
    fn offer(&mut self, excess: i128, count: usize, picked: u128) {
        if self.best.is_some_and(|(e, c, _)| (excess, count) >= (e, c)) {
            return;
        }
        self.best = Some((excess, count, picked));
        self.done = excess == 0 && count == self.min_count;
    }
}
