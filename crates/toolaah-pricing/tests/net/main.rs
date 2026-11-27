//! U1.10 (M07): `price_net`, net = MCX + premium (FR-78; 03-hld-modules §2 M07).
//! Every test name contains `net`, so `-E 'test(/net/)'` selects them all.

use proptest::prelude::*;
use toolaah_ports::{MockPricing, Net, PriceInput, Pricing, PricingErr, PricingType};
use toolaah_pricing::net::price_net;
use toolaah_types::{Money, Qty, value_at_rate};

const ONE_UNIT: Qty = Qty::from_e4(10_000);

fn input(
    pricing_type: PricingType,
    qty: Qty,
    mcx: Option<i64>,
    premium: Option<i64>,
) -> PriceInput {
    let mut trade = PriceInput::new(pricing_type, qty);
    trade.mcx_paise = mcx.map(Money::from_paise);
    trade.premium_paise = premium.map(Money::from_paise);
    trade
}

/// AT-FR-78-a fixture: MCX 70000 + premium -400 = 69600.
fn fixture(pricing_type: PricingType) -> PriceInput {
    input(pricing_type, ONE_UNIT, Some(70_000), Some(-400))
}

/// Calls `price_net` and checks the input is unchanged afterwards (zero writes).
fn priced(trade: &PriceInput) -> Result<Net, PricingErr> {
    let before = *trade;
    let out = price_net(trade);
    assert_eq!(*trade, before, "price_net changed its input");
    out
}

#[test]
fn net_at_fr_78_a() {
    for pricing_type in [PricingType::FixedMcx, PricingType::UnfixedMcxLater] {
        let out = priced(&fixture(pricing_type));
        let expected = value_at_rate(ONE_UNIT, Money::from_paise(69_600), ONE_UNIT);
        assert_eq!(out.map(|n| n.net), Ok(Money::from_paise(69_600)));
        assert_eq!(
            out.map(|n| n.value).map_err(|_| ()),
            expected.map_err(|_| ())
        );
        let value = out.map(|n| n.value);
        assert_eq!(value.map(|v| (v.numer(), v.denom())), Ok((69_600, 1)));
    }
}

#[test]
fn net_implements_port_against_mock() {
    let as_port: fn(&PriceInput) -> Result<Net, PricingErr> = price_net;
    let mut mock = MockPricing::new();
    mock.expect_price().returning(price_net);
    let port: &dyn Pricing = &mock;
    let trade = fixture(PricingType::FixedMcx);
    let direct = as_port(&trade);
    assert!(direct.is_ok());
    assert_eq!(port.price(&trade), direct);
}

#[test]
fn net_errors_typed_zero_writes() {
    let fixed = PricingType::FixedMcx;
    let cases = [
        (
            input(fixed, ONE_UNIT, None, Some(-400)),
            PricingErr::MissingField("mcx_paise"),
        ),
        (
            input(fixed, ONE_UNIT, Some(70_000), None),
            PricingErr::MissingField("premium_paise"),
        ),
        (
            input(fixed, ONE_UNIT, None, None),
            PricingErr::MissingField("mcx_paise"),
        ),
        (
            input(fixed, ONE_UNIT, Some(i64::MAX), Some(1)),
            PricingErr::Overflow,
        ),
        (
            input(fixed, Qty::from_e4(i64::MAX), Some(i64::MAX / 2), Some(0)),
            PricingErr::Overflow,
        ),
        (fixture(PricingType::Outright), PricingErr::BadPricingType),
        (fixture(PricingType::SpotUsd), PricingErr::BadPricingType),
        (
            input(PricingType::Outright, ONE_UNIT, None, None),
            PricingErr::BadPricingType,
        ),
    ];
    for (trade, err) in cases {
        assert_eq!(priced(&trade), Err(err), "case {trade:?}");
    }
}

#[test]
fn net_hot_path_100pct_lines() {
    // One call per path through src/net/; the coverage figure is in evidence/U1.10.
    let unfixed = PricingType::UnfixedMcxLater;
    assert!(priced(&fixture(PricingType::FixedMcx)).is_ok());
    assert!(priced(&fixture(unfixed)).is_ok());
    let half = input(unfixed, Qty::from_e4(5_000), Some(1), Some(0));
    let value = priced(&half).map(|n| n.value);
    assert_eq!(value.map(|v| (v.numer(), v.denom())), Ok((1, 2)));
    let missing_mcx = input(unfixed, ONE_UNIT, None, Some(1));
    assert_eq!(
        priced(&missing_mcx),
        Err(PricingErr::MissingField("mcx_paise"))
    );
    let missing_premium = input(unfixed, ONE_UNIT, Some(1), None);
    assert_eq!(
        priced(&missing_premium),
        Err(PricingErr::MissingField("premium_paise"))
    );
    let sum_overflow = input(unfixed, ONE_UNIT, Some(i64::MIN), Some(-1));
    assert_eq!(priced(&sum_overflow), Err(PricingErr::Overflow));
    let value_overflow = input(unfixed, Qty::from_e4(i64::MIN), Some(i64::MAX), Some(0));
    assert_eq!(priced(&value_overflow), Err(PricingErr::Overflow));
    assert_eq!(
        priced(&fixture(PricingType::SpotUsd)),
        Err(PricingErr::BadPricingType)
    );
}

fn any_pricing_type() -> impl Strategy<Value = PricingType> {
    prop_oneof![
        Just(PricingType::FixedMcx),
        Just(PricingType::UnfixedMcxLater),
        Just(PricingType::Outright),
        Just(PricingType::SpotUsd),
    ]
}

proptest! {
    #[test]
    fn net_proptest_no_panic(
        pricing_type in any_pricing_type(),
        qty in any::<i64>(),
        mcx in proptest::option::of(any::<i64>()),
        premium in proptest::option::of(any::<i64>()),
    ) {
        let trade = input(pricing_type, Qty::from_e4(qty), mcx, premium);
        match priced(&trade) {
            Ok(out) => {
                let sum = mcx.zip(premium).and_then(|(m, p)| m.checked_add(p));
                prop_assert_eq!(Some(out.net.paise()), sum);
            }
            Err(PricingErr::Overflow | PricingErr::MissingField(_) | PricingErr::BadPricingType) => {}
        }
    }
}
