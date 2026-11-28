//! Every `create` error is typed and comes before the store write; a store error passes through.

use toolaah_ports::{Error, ErrorCode, PricingType, Side, Source, UnitQty};
use toolaah_types::Qty;

use crate::{MockStore, assert_err, block_on, body, creator, ctx};

#[test]
fn create_errors_typed_zero_writes() {
    let mut zero_qty = body(Side::Buy, PricingType::FixedMcx);
    zero_qty.qty = UnitQty::new(Qty::from_e4(0), "KG");
    let mut bad_type = body(Side::Buy, PricingType::FixedMcx);
    bad_type.trade_type = "FOO".to_string();
    // qty is checked before trade_type, and both before source.
    let mut both = bad_type.clone();
    both.qty = UnitQty::new(Qty::from_e4(-5), "KG");

    let cases = [
        (zero_qty, Source::Ui, "qty"),
        (bad_type.clone(), Source::Ui, "trade_type"),
        (both, Source::System, "qty"),
        (bad_type, Source::System, "trade_type"),
        (
            body(Side::Sell, PricingType::Outright),
            Source::System,
            "source",
        ),
    ];
    for (b, source, field) in cases {
        let mut store = MockStore::new();
        store.expect_insert().never();
        let err = block_on(creator(store).create(&ctx(source), b)).unwrap_err();
        assert_err(&err, ErrorCode::Validation, field);
    }

    // A store error is returned unchanged.
    let mut store = MockStore::new();
    store
        .expect_insert()
        .times(1)
        .returning(|_| Err(Error::new(ErrorCode::Internal, "db down")));
    let err =
        block_on(creator(store).create(&ctx(Source::Ui), body(Side::Buy, PricingType::FixedMcx)))
            .unwrap_err();
    assert_eq!(err, Error::new(ErrorCode::Internal, "db down"));
}
