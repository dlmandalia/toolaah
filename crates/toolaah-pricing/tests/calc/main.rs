//! CR-109 (M07): `PriceCalc`, the single `impl Pricing`, routes to `net::price_net`,
//! `spot::price` and `round_inr::round_inr` (FR-45, FR-58, FR-78; 03-hld-modules §2 M07).
//! Every test name contains `calc`, so `-E 'test(/calc/)'` selects them all.

use proptest::prelude::*;
use toolaah_ports::{Net, PriceInput, Pricing, PricingErr, PricingType};
use toolaah_pricing::calc::PriceCalc;
use toolaah_pricing::net::price_net;
use toolaah_pricing::round_inr::round_inr;
use toolaah_pricing::spot;
use toolaah_types::{ExactMoney, Money, Qty, TypesError, value_at_rate};

const ONE_UNIT: Qty = Qty::from_e4(10_000);

/// AT-FR-78-a fixture: MCX 70000 + premium -400 = 69600.
fn mcx(pricing_type: PricingType, mcx: Option<i64>, premium: Option<i64>) -> PriceInput {
    let mut t = PriceInput::new(pricing_type, ONE_UNIT);
    t.mcx_paise = mcx.map(Money::from_paise);
    t.premium_paise = premium.map(Money::from_paise);
    t
}

/// FR-58 / AT-FR-58-a vector: silver, 1000 kg, ADR-010 constants 5000 / 155.5174.
fn spot_vector(pricing_type: PricingType) -> PriceInput {
    let mut t = PriceInput::new(pricing_type, Qty::from_e4(10_000_000));
    t.spot_usd_oz_e4 = Some(531_700);
    t.spot_prem_usd_oz_e4 = Some(5_500);
    t.fx_usd_inr_e4 = Some(945_300);
    t.duty_inr_per_unit_paise = Some(Money::from_paise(2_461_200));
    t.spot_const_a = Some(50_000_000);
    t.spot_const_b = Some(1_555_174);
    t
}

/// Every price field set, the GST-inclusive price included.
fn all_fields(pricing_type: PricingType) -> PriceInput {
    let mut t = spot_vector(pricing_type);
    t.mcx_paise = Some(Money::from_paise(70_000));
    t.premium_paise = Some(Money::from_paise(-400));
    t.gst_incl_price_paise = Some(Money::from_paise(71_688));
    t
}

/// Prices through `&dyn Pricing` and checks the input is unchanged afterwards (zero writes).
fn priced(t: &PriceInput) -> Result<Net, PricingErr> {
    let p: &dyn Pricing = &PriceCalc;
    let before = *t;
    let out = p.price(t);
    assert_eq!(*t, before, "PriceCalc::price changed its input");
    out
}

/// Exactly `n / d` paise (`d > 0`), built the only public way.
fn exact(n: i64, d: i64) -> Result<ExactMoney, TypesError> {
    value_at_rate(Qty::from_e4(n), Money::from_paise(1), Qty::from_e4(d))
}

/// Rounds through `&dyn Pricing` and checks the input is unchanged afterwards.
fn rounded(value: ExactMoney) -> Result<Money, PricingErr> {
    let p: &dyn Pricing = &PriceCalc;
    let before = value;
    let out = p.round_inr(value);
    assert_eq!(value, before, "PriceCalc::round_inr changed its input");
    out
}

#[test]
fn calc_price_dispatch_per_pricing_type() -> Result<(), TypesError> {
    // FR-78: FIXED_MCX and UNFIXED_MCX_LATER go to price_net.
    let want = Net::new(
        Money::from_paise(69_600),
        value_at_rate(ONE_UNIT, Money::from_paise(69_600), ONE_UNIT)?,
    );
    for ty in [PricingType::FixedMcx, PricingType::UnfixedMcxLater] {
        let t = mcx(ty, Some(70_000), Some(-400));
        assert_eq!(priced(&t), Ok(want), "{ty:?}");
        assert_eq!(priced(&t), price_net(&t), "{ty:?}");
    }

    // FR-58: SPOT_USD goes to spot::price.
    let t = spot_vector(PricingType::SpotUsd);
    let net = priced(&t);
    assert_eq!(net, spot::price(&t));
    let net = net.unwrap_or_else(|e| panic!("FR-58 vector failed: {e:?}"));
    assert_eq!(net.net, Money::from_paise(18_787_835));
    assert_eq!(rounded(net.value), Ok(Money::from_paise(18_787_834_800)));
    // x1.03 GST in the test only, then the one rounding through the port: 193,514,699 rupees.
    let numer = net
        .value
        .numer()
        .checked_mul(103)
        .and_then(|n| i64::try_from(n).ok());
    let denom = net
        .value
        .denom()
        .checked_mul(100)
        .and_then(|d| i64::try_from(d).ok());
    let (Some(numer), Some(denom)) = (numer, denom) else {
        panic!("FR-58 value x1.03 does not fit i64");
    };
    assert_eq!(
        rounded(exact(numer, denom)?),
        Ok(Money::from_paise(19_351_469_900))
    );

    // OUTRIGHT has no written pricing rule (evidence/CR-109/defects.md).
    assert_eq!(
        priced(&all_fields(PricingType::Outright)),
        Err(PricingErr::BadPricingType)
    );
    Ok(())
}

#[test]
fn calc_price_errors_pass_through() {
    let fixed = PricingType::FixedMcx;
    let mut no_spot = spot_vector(PricingType::SpotUsd);
    no_spot.spot_usd_oz_e4 = None;
    let mut zero_b = spot_vector(PricingType::SpotUsd);
    zero_b.spot_const_b = Some(0);
    let cases = [
        (
            mcx(fixed, None, Some(-400)),
            PricingErr::MissingField("mcx_paise"),
        ),
        (
            mcx(fixed, Some(70_000), None),
            PricingErr::MissingField("premium_paise"),
        ),
        (no_spot, PricingErr::MissingField("spot_usd_oz_e4")),
        (zero_b, PricingErr::Overflow),
        (mcx(fixed, Some(i64::MAX), Some(1)), PricingErr::Overflow),
    ];
    for (t, err) in cases {
        assert_eq!(priced(&t), Err(err), "case {t:?}");
    }
}

#[test]
fn calc_round_inr_table() -> Result<(), TypesError> {
    // FR-45: 10.49 / 10.50 / 10.51 -> 10 / 11 / 11 rupees; negatives away from zero.
    let fr_45 = [
        (1049, 1000),
        (1050, 1100),
        (1051, 1100),
        (-1049, -1000),
        (-1050, -1100),
    ];
    for (paise, want) in fr_45 {
        assert_eq!(
            rounded(exact(paise, 1)?),
            Ok(Money::from_paise(want)),
            "{paise}"
        );
    }
    // i64::MAX/MIN boundary rows (tests/round_inr `round_inr_errors_typed_zero_writes`).
    let boundary = [
        (i64::MAX - 50, 9_223_372_036_854_775_800),
        (i64::MIN + 50, -9_223_372_036_854_775_800),
        (i64::MAX, 9_223_372_036_854_775_800),
        (i64::MIN, -9_223_372_036_854_775_800),
    ];
    for (paise, want) in boundary {
        assert_eq!(
            rounded(exact(paise, 1)?),
            Ok(Money::from_paise(want)),
            "{paise}"
        );
    }
    Ok(())
}

#[test]
fn calc_send_sync_static() {
    fn assert_bounds<T: Send + Sync + 'static>() {}
    assert_bounds::<PriceCalc>();
    let boxed: Box<dyn Pricing> = Box::new(PriceCalc);
    let t = mcx(PricingType::FixedMcx, Some(70_000), Some(-400));
    assert_eq!(
        boxed.price(&t).map(|n| n.net),
        Ok(Money::from_paise(69_600))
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

/// The function `PriceCalc` must route `pricing_type` to.
fn direct(t: &PriceInput) -> Result<Net, PricingErr> {
    match t.pricing_type {
        PricingType::FixedMcx | PricingType::UnfixedMcxLater => price_net(t),
        PricingType::SpotUsd => spot::price(t),
        _ => Err(PricingErr::BadPricingType),
    }
}

proptest! {
    #[test]
    fn calc_proptest_price_matches_delegate(
        ty in any_pricing_type(),
        qty in any::<i64>(),
        m in any::<Option<i64>>(),
        pr in any::<Option<i64>>(),
        g in any::<Option<i64>>(),
        s in any::<Option<i64>>(),
        sp in any::<Option<i64>>(),
        f in any::<Option<i64>>(),
        d in any::<Option<i64>>(),
        a in any::<Option<i64>>(),
        b in any::<Option<i64>>(),
    ) {
        let mut t = PriceInput::new(ty, Qty::from_e4(qty));
        t.mcx_paise = m.map(Money::from_paise);
        t.premium_paise = pr.map(Money::from_paise);
        t.gst_incl_price_paise = g.map(Money::from_paise);
        t.spot_usd_oz_e4 = s;
        t.spot_prem_usd_oz_e4 = sp;
        t.fx_usd_inr_e4 = f;
        t.duty_inr_per_unit_paise = d.map(Money::from_paise);
        t.spot_const_a = a;
        t.spot_const_b = b;
        let got = priced(&t);
        prop_assert_eq!(got, direct(&t));
        if ty == PricingType::Outright {
            prop_assert_eq!(got, Err(PricingErr::BadPricingType));
        }
    }

    #[test]
    fn calc_proptest_round_inr_matches_delegate(
        n in any::<i64>(),
        d in prop_oneof![1..=1_000i64, 1..=i64::MAX],
    ) {
        let value = exact(n, d).map_err(|e| TestCaseError::fail(format!("{e}")))?;
        prop_assert_eq!(rounded(value), round_inr(value));
    }
}
