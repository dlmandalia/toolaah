//! U1.12 SPOT_USD pricing (FR-58, AT-FR-58-a; ADR-010 constants).
//!
//! Rate in paise per base unit, exact, before GST:
//!
//! `R = ((S + P) * A * F + D * 1_000_000 * B) / (1_000_000 * B)`
//!
//! with `S` = `spot_usd_oz_e4`, `P` = `spot_prem_usd_oz_e4`, `F` = `fx_usd_inr_e4`,
//! `D` = `duty_inr_per_unit_paise`, `A` = `spot_const_a`, `B` = `spot_const_b`.
//! The 1_000_000 joins the two 1e-4 scales (spot, FX) with 100 paise per rupee.
//! `A` and `B` only act as the ratio `A / B`, so they must share one scale
//! (silver 5000 / 155.5174 as `50_000_000` / `1_555_174`, ADR-010).
//!
//! `Net.value` is exactly `qty * R`: the fraction is reduced in checked i128 and
//! passed to `value_at_rate`. `Net.net` is `R` rounded once to paise, .50 away
//! from zero, for display only. The result is pre-GST; GST, TDS and the rupee
//! round-off are not applied here (FR-58 "then GST", FR-45).
//!
//! Errors, first failure wins:
//!
//! | Input | Error |
//! |---|---|
//! | `pricing_type != SpotUsd` | `BadPricingType` |
//! | absent field, in the order above `S, P, F, D, A, B` | `MissingField("<field>")` |
//! | `spot_const_b <= 0` | `Overflow` |
//! | checked i128 math fails, a reduced term or `Net.net` exceeds i64, or `value_at_rate` fails | `Overflow` |

use toolaah_ports::{Net, PriceInput, PricingErr, PricingType};
use toolaah_types::{Money, Qty, value_at_rate};

/// Paise per rupee times the 1e-4 scales of spot and FX.
const SCALE: i128 = 1_000_000;
/// Qty is in 1e-4 of the base unit.
const QTY_SCALE: i128 = 10_000;

/// Prices a `SPOT_USD` trade: exact pre-GST value and paise rate (FR-58).
pub fn price(trade: &PriceInput) -> Result<Net, PricingErr> {
    if trade.pricing_type != PricingType::SpotUsd {
        return Err(PricingErr::BadPricingType);
    }
    let s = field(trade.spot_usd_oz_e4, "spot_usd_oz_e4")?;
    let p = field(trade.spot_prem_usd_oz_e4, "spot_prem_usd_oz_e4")?;
    let f = field(trade.fx_usd_inr_e4, "fx_usd_inr_e4")?;
    let d = field(
        trade.duty_inr_per_unit_paise.map(Money::paise),
        "duty_inr_per_unit_paise",
    )?;
    let a = field(trade.spot_const_a, "spot_const_a")?;
    let b = field(trade.spot_const_b, "spot_const_b")?;
    if b <= 0 {
        return Err(PricingErr::Overflow);
    }

    let m = SCALE.checked_mul(b).ok_or(PricingErr::Overflow)?;
    let usd = s.checked_add(p).ok_or(PricingErr::Overflow)?;
    let n = usd
        .checked_mul(a)
        .and_then(|v| v.checked_mul(f))
        .and_then(|v| d.checked_mul(m).and_then(|duty| v.checked_add(duty)))
        .ok_or(PricingErr::Overflow)?;

    // Exact rate per 1e-4 unit, in lowest terms, so value_at_rate keeps every sub-paise.
    let den = m.checked_mul(QTY_SCALE).ok_or(PricingErr::Overflow)?;
    let g = gcd(n, den)?;
    let rate = narrow(n.checked_div(g).ok_or(PricingErr::Overflow)?)?;
    let basis = narrow(den.checked_div(g).ok_or(PricingErr::Overflow)?)?;
    let value = value_at_rate(trade.qty, Money::from_paise(rate), Qty::from_e4(basis))
        .map_err(|_| PricingErr::Overflow)?;

    Ok(Net::new(Money::from_paise(round_half_away(n, m)?), value))
}

/// The field's value widened to i128, or `MissingField(name)`.
fn field(v: Option<i64>, name: &'static str) -> Result<i128, PricingErr> {
    v.map(i128::from).ok_or(PricingErr::MissingField(name))
}

/// Narrows to i64, or `Overflow`.
fn narrow(v: i128) -> Result<i64, PricingErr> {
    i64::try_from(v).map_err(|_| PricingErr::Overflow)
}

/// `n / m` for `m > 0`, rounded once to a whole number, .50 away from zero.
fn round_half_away(n: i128, m: i128) -> Result<i64, PricingErr> {
    let q = n.checked_div(m).ok_or(PricingErr::Overflow)?;
    let r = n.checked_rem(m).ok_or(PricingErr::Overflow)?;
    let twice = r
        .unsigned_abs()
        .checked_mul(2)
        .ok_or(PricingErr::Overflow)?;
    let q = if twice >= m.unsigned_abs() {
        q.checked_add(n.signum()).ok_or(PricingErr::Overflow)?
    } else {
        q
    };
    narrow(q)
}

/// Greatest common divisor of `|a|` and `b`, for `b > 0`.
fn gcd(a: i128, b: i128) -> Result<i128, PricingErr> {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a.checked_rem(b).ok_or(PricingErr::Overflow)?);
    }
    i128::try_from(a).map_err(|_| PricingErr::Overflow)
}
