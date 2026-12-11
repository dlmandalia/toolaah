//! Trade-type list (FR-104) and the INCOMPLETE / price-state rule (FR-7, ADR-010).

use toolaah_ports::{PriceState, PricingType, Side, TradeCreate};

/// `trade_type` of a trade missing a rate its pricing type needs.
pub(super) const INCOMPLETE: &str = "INCOMPLETE";

const TRADE_TYPES: &[&str] = &["NORMAL", INCOMPLETE];

/// Allowed `trade_type` values. FR-104: the same list for every side.
pub fn trade_types(_side: Side) -> &'static [&'static str] {
    TRADE_TYPES
}

/// The `trade_type` and `PriceState` to store for `body` (FR-7).
pub fn resolve(body: &TradeCreate) -> (String, PriceState) {
    let has_rates = match body.pricing_type {
        PricingType::FixedMcx => body.premium_paise.is_some() && body.mcx_paise.is_some(),
        PricingType::UnfixedMcxLater => body.premium_paise.is_some(),
        PricingType::Outright => body.gst_incl_price_paise.is_some(),
        PricingType::SpotUsd => {
            body.spot_usd_oz_e4.is_some()
                && body.spot_prem_usd_oz_e4.is_some()
                && body.fx_usd_inr_e4.is_some()
                && body.duty_inr_per_unit_paise.is_some()
        }
        _ => false,
    };
    if !has_rates || body.trade_type == INCOMPLETE {
        (INCOMPLETE.to_string(), PriceState::OpenUnpriced)
    } else if body.pricing_type == PricingType::UnfixedMcxLater {
        (body.trade_type.clone(), PriceState::OpenUnpriced)
    } else {
        (body.trade_type.clone(), PriceState::OpenPriced)
    }
}
