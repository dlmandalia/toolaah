//! U1.22 pins: keep valid pinned bars, hand the rest to the solver (FR-84; 03-hld-modules §2 M11).

use toolaah_ports::{PlanLine, PriceState, SolveBar, SolveErr, SolveInput, SolveTrade};
use toolaah_types::Qty;

/// Most bars, and most pins, one solve takes (04-lld/01-budgets-pure M11).
const MAX_ITEMS: usize = 100;

/// Valid pins kept, bars still free and trades still open (FR-84; 03-hld-modules §2 M11).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinSplit {
    /// Valid pins, once each, in first-seen order, with `pinned = true`.
    pub kept: Vec<PlanLine>,
    /// Input bars minus the kept bars, in input order.
    pub free_bars: Vec<SolveBar>,
    /// Input trades with `qty` reduced by kept weight; fully covered trades left out.
    pub open_trades: Vec<SolveTrade>,
}

/// Splits `input` into kept pins, free bars and open trades (FR-84; 03-hld-modules §2 M11).
///
/// A pin is valid when its trade appears once and is priced (FR-82), its bar appears
/// once with weight above zero, and no other pin puts the bar on a different trade.
/// Invalid pins are dropped. More than 100 bars or pins gives `TooMany(n)`; quantity
/// overflow gives `Infeasible`.
pub fn split_pins(input: &SolveInput) -> Result<PinSplit, SolveErr> {
    check_len(input.bars.len())?;
    check_len(input.pins.len())?;

    let mut kept: Vec<PlanLine> = Vec::with_capacity(input.pins.len());
    for p in &input.pins {
        // Rule (e) makes every valid pin on a bar name the same trade, so one per bar.
        if is_valid(input, p) && !kept.iter().any(|k| k.bar_id == p.bar_id) {
            kept.push(PlanLine::new(p.bar_id, p.trade_id, true));
        }
    }

    let free_bars = input
        .bars
        .iter()
        .filter(|b| !kept.iter().any(|k| k.bar_id == b.id))
        .copied()
        .collect();

    let mut open_trades = Vec::with_capacity(input.trades.len());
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
        if !has_pin {
            open_trades.push(*t);
            continue;
        }
        let remaining = t
            .qty
            .checked_sub(pinned)
            .map_err(|_| SolveErr::Infeasible)?;
        if remaining.e4() > 0 {
            let mut open = *t;
            open.qty = remaining;
            open_trades.push(open);
        }
    }

    Ok(PinSplit {
        kept,
        free_bars,
        open_trades,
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
