//! U1.20 FIFO order for the M11 solver (FR-18, FR-82; 03-hld-modules §2 M11).

use bumpalo::Bump;
use toolaah_ports::{PriceState, SolveTrade};

/// Priced trades in FIFO order: `trade_day` ascending, then `serial`, the same
/// rule for buys and sells (FR-18; 03-hld-modules §2 M11).
///
/// Only `PriceState::OpenPriced` trades are kept, so an unpriced trade gets no
/// bars (FR-82). The order is stable: equal day and serial keep input order. The
/// result lives in `bump` and the sort is in place, so this makes no heap
/// allocation (04-lld/01-budgets-pure M11).
#[must_use]
pub fn fifo_order<'b>(trades: &[SolveTrade], bump: &'b Bump) -> &'b [SolveTrade] {
    let priced = || {
        trades
            .iter()
            .enumerate()
            .filter(|(_, t)| matches!(t.price_state, PriceState::OpenPriced))
    };
    let Some((_, &first)) = priced().next() else {
        return &[];
    };
    // The input position is the last key, so the unstable in-place sort keeps ties in order.
    let keyed = bump.alloc_slice_fill_copy(priced().count(), (0, first));
    for (slot, (at, t)) in keyed.iter_mut().zip(priced()) {
        *slot = (at, *t);
    }
    keyed.sort_unstable_by_key(|&(at, t)| (t.trade_day, t.serial, at));
    bump.alloc_slice_fill_iter(keyed.iter().map(|&(_, t)| t))
}
