//! AT-FR-57-a: buy and sell go through one code path; only `side` differs.

use std::sync::{Arc, Mutex};

use toolaah_ports::{PricingType, Side, Source};

use crate::{block_on, body, creator, ctx, store_capturing};

#[test]
fn create_at_fr_57_a() {
    for pt in [
        PricingType::FixedMcx,
        PricingType::UnfixedMcxLater,
        PricingType::Outright,
        PricingType::SpotUsd,
    ] {
        let run = |side| {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let trade =
                block_on(creator(store_capturing(&seen)).create(&ctx(Source::Ui), body(side, pt)))
                    .unwrap();
            let new = seen.lock().unwrap().remove(0);
            (new, trade)
        };
        let (mut buy_new, mut buy) = run(Side::Buy);
        let (sell_new, sell) = run(Side::Sell);
        assert_eq!(buy_new.body.side, Side::Buy);
        assert_eq!(sell_new.body.side, Side::Sell);
        assert_eq!(buy.side, Side::Buy);
        assert_eq!(sell.side, Side::Sell);
        buy_new.body.side = Side::Sell;
        buy.side = Side::Sell;
        assert_eq!(buy_new, sell_new, "{pt:?}");
        assert_eq!(buy, sell, "{pt:?}");
    }
}
