//! U1.11: whole-INR rounding, .50 up, and the round-off line (FR-45; 03-hld-modules §2 M07).
//!
//! Both functions delegate to the one rounding rule in `toolaah-types`; the
//! wave integrator calls `round_inr` from the single `impl Pricing`.

use toolaah_ports::PricingErr;
use toolaah_types::{ExactMoney, Money, Rounded};

/// Rounds an exact final amount once to whole rupees, .50 away from zero, with no mid-step
/// rounding (FR-45; 03-hld-modules §2 M07 `Pricing::round_inr`).
pub fn round_inr(value: ExactMoney) -> Result<Money, PricingErr> {
    value.round_rupee().map_err(|_| PricingErr::Overflow)
}

/// Rounds a final paise line to whole rupees, .50 away from zero, and returns the signed
/// round-off line (`rounded - line`) to show (FR-45; 03-hld-modules §2 M07).
pub fn round_off_line(line: Money) -> Result<Rounded, PricingErr> {
    line.round_rupee().map_err(|_| PricingErr::Overflow)
}
