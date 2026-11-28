//! AT-FR-7-a: a trade missing a rate its pricing type needs is saved as `INCOMPLETE` / `OPEN_UNPRICED`.

use std::sync::{Arc, Mutex};

use toolaah_ports::{PriceState, PricingType, Side, Source, TradeCreate};
use toolaah_trade::create::resolve;

use crate::{block_on, body, creator, ctx, store_capturing};

/// Clears one rate field.
type Clear = fn(&mut TradeCreate);

#[test]
fn create_at_fr_7_a() {
    // FIXED_MCX without MCX, both sides: one insert, INCOMPLETE and unpriced, INCOMPLETE returned.
    for side in [Side::Buy, Side::Sell] {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut b = body(side, PricingType::FixedMcx);
        b.mcx_paise = None;
        let trade = block_on(creator(store_capturing(&seen)).create(&ctx(Source::Ui), b)).unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].body.trade_type, "INCOMPLETE", "{side:?}");
        assert_eq!(seen[0].price_state, PriceState::OpenUnpriced, "{side:?}");
        assert_eq!(trade.trade_type, "INCOMPLETE", "{side:?}");
        assert_eq!(trade.side, side);
    }

    // FIXED_MCX with premium and MCX: NORMAL, priced.
    let seen = Arc::new(Mutex::new(Vec::new()));
    let b = body(Side::Buy, PricingType::FixedMcx);
    let trade = block_on(creator(store_capturing(&seen)).create(&ctx(Source::Ui), b)).unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].body.trade_type, "NORMAL");
    assert_eq!(seen[0].price_state, PriceState::OpenPriced);
    assert_eq!(trade.trade_type, "NORMAL");

    // Complete UNFIXED_MCX_LATER: NORMAL, unpriced until MCX is fixed.
    let seen = Arc::new(Mutex::new(Vec::new()));
    let b = body(Side::Sell, PricingType::UnfixedMcxLater);
    block_on(creator(store_capturing(&seen)).create(&ctx(Source::Wa), b)).unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].body.trade_type, "NORMAL");
    assert_eq!(seen[0].price_state, PriceState::OpenUnpriced);
}

#[test]
fn create_resolve_required_fields_per_pricing_type() {
    let priced = |pt| {
        if pt == PricingType::UnfixedMcxLater {
            PriceState::OpenUnpriced
        } else {
            PriceState::OpenPriced
        }
    };
    let all = [
        PricingType::FixedMcx,
        PricingType::UnfixedMcxLater,
        PricingType::Outright,
        PricingType::SpotUsd,
    ];
    for pt in all {
        let b = body(Side::Buy, pt);
        assert_eq!(resolve(&b), ("NORMAL".to_string(), priced(pt)), "{pt:?}");
    }

    // Removing any one required field makes the trade INCOMPLETE and unpriced.
    let incomplete = ("INCOMPLETE".to_string(), PriceState::OpenUnpriced);
    let cases: [(PricingType, &str, Clear); 8] = [
        (PricingType::FixedMcx, "premium", |b| b.premium_paise = None),
        (PricingType::FixedMcx, "mcx", |b| b.mcx_paise = None),
        (PricingType::UnfixedMcxLater, "premium", |b| {
            b.premium_paise = None
        }),
        (PricingType::Outright, "gst_incl", |b| {
            b.gst_incl_price_paise = None
        }),
        (PricingType::SpotUsd, "spot", |b| b.spot_usd_oz_e4 = None),
        (PricingType::SpotUsd, "spot_prem", |b| {
            b.spot_prem_usd_oz_e4 = None
        }),
        (PricingType::SpotUsd, "fx", |b| b.fx_usd_inr_e4 = None),
        (PricingType::SpotUsd, "duty", |b| {
            b.duty_inr_per_unit_paise = None
        }),
    ];
    for (pt, name, clear) in cases {
        let mut b = body(Side::Sell, pt);
        clear(&mut b);
        assert_eq!(resolve(&b), incomplete, "{pt:?} without {name}");
    }

    // UNFIXED_MCX_LATER without MCX is not incomplete.
    let b = body(Side::Buy, PricingType::UnfixedMcxLater);
    assert_eq!(b.mcx_paise, None);
    assert_eq!(resolve(&b).0, "NORMAL");

    // A caller-sent INCOMPLETE with every rate present stays INCOMPLETE and unpriced.
    let mut b = body(Side::Buy, PricingType::Outright);
    b.trade_type = "INCOMPLETE".to_string();
    assert_eq!(resolve(&b), incomplete);
}
