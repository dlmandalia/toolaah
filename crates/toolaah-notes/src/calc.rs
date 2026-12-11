//! U2.25 M38 qty-cut settle calc: `qty x (sell_net - buyback_net)`, each net its own MCX + premium (FR-126).
//!
//! Pure and sync: integer paise, qty 1e-4, i128 intermediates; the exact amount is rounded once to
//! whole rupees, .50 away from zero (FR-45). The amount is the whole total: no tax applies to a CN/DN
//! (FR-129, B6; 04-lld/05-delta-v027-notes §1, §3).

use toolaah_ports::{Calc, CalcErr, CalcInput, CalcOut, NoteKind};
use toolaah_types::{ExactMoney, Money, Qty, TypesError, value_at_rate};

/// Rates are per one unit of qty: 1.0000 in 1e-4 units (notes §3: diff per kg).
const PER_UNIT: Qty = Qty::from_e4(10_000);

/// One side of the cut, in paise per one unit of qty; `prem` may be negative (FR-126, notes §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SideRate {
    /// MCX rate (FR-126).
    pub mcx: Money,
    /// This side's own premium (FR-126).
    pub prem: Money,
}

impl SideRate {
    /// Net rate `mcx + prem`, or `Overflow` (FR-126, notes §3).
    pub fn net(self) -> Result<Money, TypesError> {
        self.mcx.checked_add(self.prem)
    }
}

/// Note direction from the sign of the rounded amount (notes §3; ADR-020 §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// DN: the party pays, amount > 0 (notes §3).
    Receivable,
    /// CN: we pay, amount < 0 (notes §3).
    Payable,
    /// No note: diff = 0, or the amount rounds to Rs 0 (notes §3).
    NoNote,
}

/// Result of one qty-cut settle calc (FR-126, FR-45, notes §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettleCalc {
    /// Cut qty, echoed, 1e-4 units (FR-126).
    pub qty: Qty,
    /// Sell side MCX + premium, paise per unit (FR-126).
    pub sell_net: Money,
    /// Buy-back side MCX + premium, paise per unit (FR-126).
    pub buyback_net: Money,
    /// `sell_net - buyback_net`, paise per unit (notes §3).
    pub diff_per_unit: Money,
    /// `qty x diff_per_unit`, sub-paise kept (FR-45: full mid-step precision).
    pub exact: ExactMoney,
    /// `exact` rounded once to whole rupees, signed; the total, no tax added (FR-45, FR-129).
    pub amount: Money,
    /// DN, CN or no note (notes §3).
    pub direction: Direction,
}

impl SettleCalc {
    /// Round-off `amount - exact` as `(numer, denom)` paise, the shown round-off line (FR-45, AT-FR-127-e).
    pub fn round_off(&self) -> (i128, i128) {
        let denom = self.exact.denom();
        // |amount| < 2^63 paise and denom divides 10_000, so both terms stay far below i128::MAX.
        let numer = i128::from(self.amount.paise())
            .saturating_mul(denom)
            .saturating_sub(self.exact.numer());
        (numer, denom)
    }
}

/// Settles a qty-cut: nets, diff, exact amount, one FR-45 rounding; `Overflow` on any overflow (FR-126, FR-45, notes §3).
pub fn settle(qty: Qty, sell: SideRate, buyback: SideRate) -> Result<SettleCalc, TypesError> {
    let sell_net = sell.net()?;
    let buyback_net = buyback.net()?;
    let diff_per_unit = sell_net.checked_sub(buyback_net)?;
    let exact = value_at_rate(qty, diff_per_unit, PER_UNIT)?;
    let amount = exact.round_rupee()?;
    let direction = match amount.paise() {
        a if a > 0 => Direction::Receivable,
        a if a < 0 => Direction::Payable,
        _ => Direction::NoNote,
    };
    Ok(SettleCalc {
        qty,
        sell_net,
        buyback_net,
        diff_per_unit,
        exact,
        amount,
        direction,
    })
}

/// The M38 `Calc` port over `settle`, nets passed in whole (notes §1, §3; ADR-020 §7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NotesCalc;

impl Calc for NotesCalc {
    /// Delegates to `settle` with each net as MCX and a zero premium (notes §3).
    fn settle(&self, input: &CalcInput) -> Result<CalcOut, CalcErr> {
        let side = |net| SideRate {
            mcx: net,
            prem: Money::from_paise(0),
        };
        // The basis is fixed and positive, so overflow is the only error `settle` can return.
        let out = settle(input.qty, side(input.sell_net), side(input.buyback_net))
            .map_err(|_| CalcErr::Overflow)?;
        let kind = match out.direction {
            Direction::Receivable => Some(NoteKind::Dn),
            Direction::Payable => Some(NoteKind::Cn),
            Direction::NoNote => None,
        };
        Ok(CalcOut {
            diff_per_kg: out.diff_per_unit,
            amount_rupee: out.amount.paise() / 100,
            kind,
        })
    }
}
