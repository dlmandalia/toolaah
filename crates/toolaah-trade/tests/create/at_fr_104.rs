//! AT-FR-104-a: one trade-type list for both sides; an unknown type is rejected with no write.

use toolaah_ports::{ErrorCode, PricingType, Side, Source};
use toolaah_trade::create::trade_types;

use crate::{MockStore, assert_err, block_on, body, creator, ctx};

#[test]
fn create_at_fr_104_a() {
    let buy = trade_types(Side::Buy);
    let sell = trade_types(Side::Sell);
    assert!(!buy.is_empty());
    assert!(buy.iter().all(|t| sell.contains(t)));
    assert!(sell.iter().all(|t| buy.contains(t)));
    assert!(buy.contains(&"NORMAL") && buy.contains(&"INCOMPLETE"));

    for bad in ["FOO", "normal", ""] {
        let mut b = body(Side::Sell, PricingType::FixedMcx);
        b.trade_type = bad.to_string();
        let mut store = MockStore::new();
        store.expect_insert().never();
        let err = block_on(creator(store).create(&ctx(Source::Ui), b)).unwrap_err();
        assert_err(&err, ErrorCode::Validation, "trade_type");
    }
}
