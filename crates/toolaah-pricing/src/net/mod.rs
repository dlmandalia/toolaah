//! U1.10 (M07): net rate = MCX + premium (FR-78; 03-hld-modules §2 M07).

use toolaah_ports::{Net, PriceInput, PricingErr, PricingType};
use toolaah_types::{Money, Qty, value_at_rate};

/// The rate is paise per one base unit (qty is in 1e-4 of the base unit).
const RATE_BASIS: Qty = Qty::from_e4(10_000);

/// Net rate `mcx_paise + premium_paise` and the exact value of `qty` at it, unrounded
/// (FR-78; 03-hld-modules §2 M07). Only `FixedMcx` and `UnfixedMcxLater` price this
/// way; `mcx_paise` is checked before `premium_paise`, and any overflow is `Overflow`.
pub fn price_net(trade: &PriceInput) -> Result<Net, PricingErr> {
    match trade.pricing_type {
        PricingType::FixedMcx | PricingType::UnfixedMcxLater => {}
        _ => return Err(PricingErr::BadPricingType),
    }
    let mcx = trade
        .mcx_paise
        .ok_or(PricingErr::MissingField("mcx_paise"))?;
    let premium = trade
        .premium_paise
        .ok_or(PricingErr::MissingField("premium_paise"))?;
    let net = mcx
        .paise()
        .checked_add(premium.paise())
        .map(Money::from_paise)
        .ok_or(PricingErr::Overflow)?;
    let value = value_at_rate(trade.qty, net, RATE_BASIS).map_err(|_| PricingErr::Overflow)?;
    Ok(Net::new(net, value))
}
