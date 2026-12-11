//! M08 tax: GST 3% on sales plus TDS at the party rate on the pre-GST taxable
//! value, purchases TDS only, no TCS (FR-59; 03-hld-modules §2 M08).
//!
//! Each line is exact in paise and rounded once to whole rupees, .50 away from
//! zero (FR-45). Pure, zero heap, profile by reference (04-lld/01-budgets-pure M08).

use toolaah_ports::{Side, Tax, TaxErr, TaxLines, TaxProfile};
use toolaah_types::Money;

/// GST rate on sales, in basis points (FR-59: 3%).
pub const GST_RATE_BP: i32 = 300;

/// Highest valid TDS rate, in basis points (100%).
const MAX_RATE_BP: i32 = 10_000;

/// Paise per rupee times basis points per unit: the divisor that turns
/// `paise * bp` into whole rupees (FR-45).
const RUPEE_STEP: i128 = 1_000_000;

/// The M08 tax calculator (FR-59, FR-45; 03-hld-modules §2 M08).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TaxCalc;

/// FR-59: sell gives GST 3% + TDS, buy gives TDS only, TCS is 0. TDS is on the
/// pre-GST taxable. Lines round once to whole rupees, .50 up (FR-45). A rate
/// outside 0..=10 000 bp is `UnknownProfile` (03-hld-modules §2 M08).
impl Tax for TaxCalc {
    fn tax(&self, side: Side, taxable: Money, profile: &TaxProfile) -> Result<TaxLines, TaxErr> {
        let bp = profile.tds_rate_bp;
        if !(0..=MAX_RATE_BP).contains(&bp) {
            return Err(TaxErr::UnknownProfile);
        }
        let gst_bp = if matches!(side, Side::Sell) {
            GST_RATE_BP
        } else {
            0
        };
        let gst = line(taxable, gst_bp)?;
        let tds = line(taxable, bp)?;
        Ok(TaxLines::new(gst, tds, Money::from_paise(0)))
    }
}

/// `taxable * bp / 10 000`, rounded once to whole rupees, half away from zero
/// (FR-45), with checked math (04-lld/01-budgets-pure M08).
fn line(taxable: Money, bp: i32) -> Result<Money, TaxErr> {
    let n = i128::from(taxable.paise())
        .checked_mul(i128::from(bp))
        .ok_or(TaxErr::Overflow)?;
    let mut q = n.checked_div(RUPEE_STEP).ok_or(TaxErr::Overflow)?;
    let r = n.checked_rem(RUPEE_STEP).ok_or(TaxErr::Overflow)?;
    if r.unsigned_abs() * 2 >= RUPEE_STEP.unsigned_abs() {
        q = q.checked_add(n.signum()).ok_or(TaxErr::Overflow)?;
    }
    let paise = q.checked_mul(100).ok_or(TaxErr::Overflow)?;
    i64::try_from(paise)
        .map(Money::from_paise)
        .map_err(|_| TaxErr::Overflow)
}
