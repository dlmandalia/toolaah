//! U1.22 pins: keep valid pinned bars, hand the rest to the solver (FR-84; 03-hld-modules §2 M11).

use arrayvec::ArrayVec;
use bumpalo::Bump;
use toolaah_ports::{PlanLine, PriceState, SolveBar, SolveErr, SolveInput, SolveTrade};
use toolaah_types::Qty;

/// Most bars, and most pins, one solve takes (04-lld/01-budgets-pure M11).
const MAX_ITEMS: usize = 128;

/// Valid pins kept, bars still free and trades still open, all in the caller's `Bump`
/// (FR-84; 03-hld-modules §2 M11; 04-lld/01-budgets-pure M11).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinSplit<'b> {
    /// Valid pins, once each, in first-seen order, with `pinned = true`.
    pub kept: &'b [PlanLine],
    /// Input bars minus the kept bars, in input order.
    pub free_bars: &'b [SolveBar],
    /// Input trades with `qty` reduced by kept weight; fully covered trades left out.
    pub open_trades: &'b [SolveTrade],
}

/// Splits `input` into kept pins, free bars and open trades (FR-84; 03-hld-modules §2 M11).
///
/// A pin is valid when its trade appears once and is priced (FR-82), its bar appears
/// once with weight above zero, and no other pin puts the bar on a different trade.
/// Invalid pins are dropped. More than 128 bars or pins gives `TooMany(n)`; quantity
/// overflow gives `Infeasible`. The three lists live in `bump`, so the split makes no heap
/// allocation (04-lld/01-budgets-pure M11).
pub fn split_pins<'b>(input: &SolveInput, bump: &'b Bump) -> Result<PinSplit<'b>, SolveErr> {
    check_len(input.bars.len())?;
    check_len(input.pins.len())?;

    let mut kept: ArrayVec<PlanLine, 128> = ArrayVec::new();
    for p in &input.pins {
        // Rule (e) makes every valid pin on a bar name the same trade, so one per bar.
        if is_valid(input, p) && !kept.iter().any(|k| k.bar_id == p.bar_id) {
            kept.push(PlanLine::new(p.bar_id, p.trade_id, true));
        }
    }

    let mut free_bars: ArrayVec<SolveBar, 128> = ArrayVec::new();
    for b in &input.bars {
        if !kept.iter().any(|k| k.bar_id == b.id) {
            free_bars.push(*b);
        }
    }

    // Trades are not capped, so the open list is a Bump copy of the input written in place.
    let open_trades = bump.alloc_slice_copy(&input.trades);
    let mut open_len = 0;
    for t in &input.trades {
        let mut pinned = Qty::from_e4(0);
        let mut has_pin = false;
        for k in kept.iter().filter(|k| k.trade_id == t.id) {
            has_pin = true;
            for b in input.bars.iter().filter(|b| b.id == k.bar_id) {
                pinned = pinned
                    .checked_add(b.weight)
                    .map_err(|_| SolveErr::Infeasible)?;
            }
        }
        let mut open = *t;
        if has_pin {
            let remaining = t
                .qty
                .checked_sub(pinned)
                .map_err(|_| SolveErr::Infeasible)?;
            if remaining.e4() <= 0 {
                continue;
            }
            open.qty = remaining;
        }
        if let Some(slot) = open_trades.get_mut(open_len) {
            *slot = open;
            open_len += 1;
        }
    }
    let open_trades: &'b [SolveTrade] = open_trades;

    Ok(PinSplit {
        kept: bump.alloc_slice_copy(&kept),
        free_bars: bump.alloc_slice_copy(&free_bars),
        open_trades: open_trades.get(..open_len).unwrap_or_default(),
    })
}

fn check_len(len: usize) -> Result<(), SolveErr> {
    if len > MAX_ITEMS {
        return Err(SolveErr::TooMany(
            u32::try_from(len).map_or(u32::MAX, u32::from),
        ));
    }
    Ok(())
}

fn is_valid(input: &SolveInput, p: &PlanLine) -> bool {
    let mut trades = input.trades.iter().filter(|t| t.id == p.trade_id);
    let priced = match (trades.next(), trades.next()) {
        (Some(t), None) => matches!(t.price_state, PriceState::OpenPriced),
        _ => false,
    };
    let mut bars = input.bars.iter().filter(|b| b.id == p.bar_id);
    let weighted = match (bars.next(), bars.next()) {
        (Some(b), None) => b.weight.e4() > 0,
        _ => false,
    };
    let clash = input
        .pins
        .iter()
        .any(|o| o.bar_id == p.bar_id && o.trade_id != p.trade_id);
    priced && weighted && !clash
}
