//! AT-FR-16-a: qty must be > 0; a rejected create makes no store call.

use toolaah_ports::{ErrorCode, PricingType, Side, Source, UnitQty};
use toolaah_types::Qty;

use crate::{MockStore, assert_err, block_on, body, creator, ctx};

#[test]
fn create_at_fr_16_a() {
    for e4 in [0, -1] {
        let mut b = body(Side::Buy, PricingType::FixedMcx);
        b.qty = UnitQty::new(Qty::from_e4(e4), "KG");
        let mut store = MockStore::new();
        store.expect_insert().never();
        let err = block_on(creator(store).create(&ctx(Source::Ui), b)).unwrap_err();
        assert_err(&err, ErrorCode::Validation, "qty");
    }
}
