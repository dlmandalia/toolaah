//! U1.20 FIFO order for the M11 solver (FR-18, FR-82; 03-hld-modules §2 M11).

use toolaah_ports::{PriceState, SolveTrade};

/// Priced trades in FIFO order: `trade_day` ascending, then `serial`, the same
/// rule for buys and sells (FR-18; 03-hld-modules §2 M11).
///
/// Only `PriceState::OpenPriced` trades are kept, so an unpriced trade gets no
/// bars (FR-82). The sort is stable: equal day and serial keep input order.
#[must_use]
pub fn fifo_order(trades: &[SolveTrade]) -> Vec<SolveTrade> {
    let mut priced: Vec<SolveTrade> = trades
        .iter()
        .filter(|t| matches!(t.price_state, PriceState::OpenPriced))
        .copied()
        .collect();
    priced.sort_by_key(|t| (t.trade_day, t.serial));
    priced
}
