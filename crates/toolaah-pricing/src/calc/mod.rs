#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
//! CR-109 (M07): `PriceCalc`, the single `impl Pricing` (03-hld-modules §2 M07).
//!
//! It only routes: `FixedMcx` / `UnfixedMcxLater` to `net::price_net` (FR-78), `SpotUsd` to
//! `spot::price` (FR-58) and `round_inr` to `round_inr::round_inr` (FR-45). Results and errors
//! pass through unchanged. `Outright` has no written pricing rule and is `BadPricingType`
//! (evidence/CR-109/defects.md). Pure: no I/O, no state, no heap.

use toolaah_ports::{Net, PriceInput, Pricing, PricingErr, PricingType};
use toolaah_types::{ExactMoney, Money};

/// The M07 pricing calculator (FR-45, FR-58, FR-78; 03-hld-modules §2 M07; CR-109).
#[derive(Clone, Copy, Debug, Default)]
pub struct PriceCalc;

/// Routes each pricing type to its tested M07 function; adds no math (CR-109).
impl Pricing for PriceCalc {
    fn price(&self, trade: &PriceInput) -> Result<Net, PricingErr> {
        match trade.pricing_type {
            PricingType::FixedMcx | PricingType::UnfixedMcxLater => crate::net::price_net(trade),
            PricingType::SpotUsd => crate::spot::price(trade),
            PricingType::Outright => Err(PricingErr::BadPricingType),
            _ => Err(PricingErr::BadPricingType),
        }
    }

    fn round_inr(&self, value: ExactMoney) -> Result<Money, PricingErr> {
        crate::round_inr::round_inr(value)
    }
}
