// U1.12 visible tests. Full names are `spot::<name>` so the issue's
// `cargo nextest run -p toolaah-pricing -E 'test(/spot/)'` selects them.

mod spot {
    use proptest::prelude::*;
    use toolaah_ports::{MockPricing, Net, PriceInput, Pricing, PricingErr, PricingType};
    use toolaah_pricing::spot::price;
    use toolaah_types::{Money, Qty};

    /// FR-58 / AT-FR-58-a vector: silver, 1000 kg, ADR-010 constants 5000 / 155.5174.
    fn vector() -> PriceInput {
        let mut t = PriceInput::new(PricingType::SpotUsd, Qty::from_e4(10_000_000));
        t.spot_usd_oz_e4 = Some(531_700);
        t.spot_prem_usd_oz_e4 = Some(5_500);
        t.fx_usd_inr_e4 = Some(945_300);
        t.duty_inr_per_unit_paise = Some(Money::from_paise(2_461_200));
        t.spot_const_a = Some(50_000_000);
        t.spot_const_b = Some(1_555_174);
        t
    }

    /// Simple input whose rate is `s * a / (1_000_000 * b)` paise per unit.
    fn simple(s: i64, a: i64, b: i64, qty: i64) -> PriceInput {
        let mut t = PriceInput::new(PricingType::SpotUsd, Qty::from_e4(qty));
        t.spot_usd_oz_e4 = Some(s);
        t.spot_prem_usd_oz_e4 = Some(0);
        t.fx_usd_inr_e4 = Some(1);
        t.duty_inr_per_unit_paise = Some(Money::from_paise(0));
        t.spot_const_a = Some(a);
        t.spot_const_b = Some(b);
        t
    }

    /// `n / d` reduced, for comparing against `ExactMoney`'s lowest terms.
    fn reduced(n: i128, d: i128) -> (i128, i128) {
        let (mut a, mut b) = (n.unsigned_abs(), d.unsigned_abs());
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let g = i128::try_from(a).unwrap_or(1);
        (n / g, d / g)
    }

    /// Calls `price` twice and checks the input is untouched both times.
    fn call(t: &PriceInput) -> Result<Net, PricingErr> {
        let before = *t;
        let first = price(t);
        assert_eq!(*t, before, "price wrote to its input");
        let second = price(t);
        assert_eq!(*t, before, "price wrote to its input");
        assert_eq!(first, second, "price is not deterministic");
        first
    }

    #[test]
    fn at_fr_58_a() {
        let net = call(&vector()).unwrap_or_else(|e| panic!("vector failed: {e:?}"));
        let (n, d) = reduced(36_522_940_311 * 10_000_000, 19_439_675);
        assert_eq!((net.value.numer(), net.value.denom()), (n, d));
        assert_eq!(net.net, Money::from_paise(18_787_835));

        // x1.03 GST in the test only, then one rounding to whole rupees, .50 away from zero.
        let num = net.value.numer() * 103;
        let den = net.value.denom() * 100 * 100;
        let rupees = (2 * num + den) / (2 * den);
        assert_eq!(rupees, 193_514_699);
        assert_eq!(rupees * 100, 19_351_469_900);

        let mut half = vector();
        half.spot_const_a = Some(25_000_000);
        half.spot_const_b = Some(777_587);
        assert_eq!(call(&half), Ok(net));
    }

    #[test]
    fn spot_implements_port_against_mock() {
        let mut mock = MockPricing::new();
        mock.expect_price().returning(price);
        mock.expect_round_inr()
            .returning(|v| v.round_rupee().map_err(|_| PricingErr::Overflow));
        let port: &dyn Pricing = &mock;

        let t = vector();
        let via_port = port.price(&t);
        assert_eq!(via_port, price(&t));
        let net = via_port.unwrap_or_else(|e| panic!("vector failed: {e:?}"));
        assert_eq!(
            port.round_inr(net.value),
            Ok(Money::from_paise(18_787_834_800))
        );

        let mut mcx = vector();
        mcx.pricing_type = PricingType::FixedMcx;
        assert_eq!(port.price(&mcx), Err(PricingErr::BadPricingType));
    }

    #[test]
    fn spot_errors_typed_zero_writes() {
        let mut cases: Vec<(PriceInput, PricingErr)> = Vec::new();
        for ty in [
            PricingType::FixedMcx,
            PricingType::UnfixedMcxLater,
            PricingType::Outright,
        ] {
            let mut t = vector();
            t.pricing_type = ty;
            cases.push((t, PricingErr::BadPricingType));
        }
        // Bad type wins over a missing field.
        let mut t = PriceInput::new(PricingType::Outright, Qty::from_e4(1));
        t.spot_usd_oz_e4 = None;
        cases.push((t, PricingErr::BadPricingType));

        let fields = [
            "spot_usd_oz_e4",
            "spot_prem_usd_oz_e4",
            "fx_usd_inr_e4",
            "duty_inr_per_unit_paise",
            "spot_const_a",
            "spot_const_b",
        ];
        for (i, name) in fields.into_iter().enumerate() {
            // Clear this field and every later one: the first absent field is reported.
            let mut t = vector();
            for later in &fields[i..] {
                clear(&mut t, later);
            }
            cases.push((t, PricingErr::MissingField(name)));
            // Clear only this field.
            let mut t = vector();
            clear(&mut t, name);
            cases.push((t, PricingErr::MissingField(name)));
        }

        let mut t = vector();
        t.spot_const_b = Some(0);
        cases.push((t, PricingErr::Overflow));
        let mut t = vector();
        t.spot_const_b = Some(-1_555_174);
        cases.push((t, PricingErr::Overflow));
        let mut t = vector();
        t.spot_usd_oz_e4 = Some(i64::MAX);
        t.spot_const_a = Some(i64::MAX);
        t.fx_usd_inr_e4 = Some(i64::MAX);
        cases.push((t, PricingErr::Overflow));

        for (t, want) in &cases {
            assert_eq!(call(t), Err(*want), "input {t:?}");
        }
    }

    fn clear(t: &mut PriceInput, name: &str) {
        match name {
            "spot_usd_oz_e4" => t.spot_usd_oz_e4 = None,
            "spot_prem_usd_oz_e4" => t.spot_prem_usd_oz_e4 = None,
            "fx_usd_inr_e4" => t.fx_usd_inr_e4 = None,
            "duty_inr_per_unit_paise" => t.duty_inr_per_unit_paise = None,
            "spot_const_a" => t.spot_const_a = None,
            "spot_const_b" => t.spot_const_b = None,
            other => panic!("unknown field {other}"),
        }
    }

    #[test]
    fn spot_hot_path_100pct_lines() {
        // Success path.
        assert!(call(&vector()).is_ok());

        // Validation branches.
        let mut t = vector();
        t.pricing_type = PricingType::FixedMcx;
        assert_eq!(call(&t), Err(PricingErr::BadPricingType));
        for name in [
            "spot_usd_oz_e4",
            "spot_prem_usd_oz_e4",
            "fx_usd_inr_e4",
            "duty_inr_per_unit_paise",
            "spot_const_a",
            "spot_const_b",
        ] {
            let mut t = vector();
            clear(&mut t, name);
            assert_eq!(call(&t), Err(PricingErr::MissingField(name)));
        }
        assert_eq!(call(&simple(1, 1, 0, 1)), Err(PricingErr::Overflow));
        assert_eq!(call(&simple(1, 1, -1, 1)), Err(PricingErr::Overflow));

        // Each checked step of N overflowing.
        let mut t = vector();
        t.spot_usd_oz_e4 = Some(i64::MAX);
        t.spot_prem_usd_oz_e4 = Some(i64::MAX);
        t.spot_const_a = Some(i64::MAX);
        t.fx_usd_inr_e4 = Some(i64::MAX);
        assert_eq!(call(&t), Err(PricingErr::Overflow));
        let mut t = vector();
        t.duty_inr_per_unit_paise = Some(Money::from_paise(i64::MAX));
        t.spot_const_b = Some(i64::MAX);
        assert_eq!(call(&t), Err(PricingErr::Overflow));
        let mut t = vector();
        t.spot_usd_oz_e4 = Some(i64::MAX);
        t.spot_const_a = Some(i64::MAX);
        t.fx_usd_inr_e4 = Some(2);
        t.duty_inr_per_unit_paise = Some(Money::from_paise(i64::MAX));
        t.spot_const_b = Some(1 << 40);
        assert_eq!(call(&t), Err(PricingErr::Overflow));

        // Reduced denominator too wide for i64: 1 / (1e10 * 1e12).
        assert_eq!(
            call(&simple(1, 1, 1_000_000_000_000, 1)),
            Err(PricingErr::Overflow)
        );
        // Reduced numerator too wide for i64.
        let mut t = simple(i64::MAX, i64::MAX, 1, 1);
        t.fx_usd_inr_e4 = Some(7);
        assert_eq!(call(&t), Err(PricingErr::Overflow));
        // Rounded net rate too wide for i64 paise while the fraction still fits.
        let mut t = simple(i64::MAX, 10_000_000, 1, 0);
        t.fx_usd_inr_e4 = Some(1);
        assert_eq!(call(&t), Err(PricingErr::Overflow));

        // value_at_rate overflow: whole value past i64 paise.
        let mut t = vector();
        t.qty = Qty::from_e4(i64::MAX);
        assert_eq!(call(&t), Err(PricingErr::Overflow));

        // Net.net rounding: below .50 stays, exactly .50 goes away from zero.
        let below = call(&simple(1, 1_499_999, 1, 10_000)).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(below.net, Money::from_paise(1));
        let half = call(&simple(1, 1_500_000, 1, 10_000)).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(half.net, Money::from_paise(2));
        assert_eq!((half.value.numer(), half.value.denom()), (3, 2));
        let neg = call(&simple(-1, 1_500_000, 1, 10_000)).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(neg.net, Money::from_paise(-2));
        assert_eq!((neg.value.numer(), neg.value.denom()), (-3, 2));
        let neg_below = call(&simple(-1, 1_499_999, 1, 10_000)).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(neg_below.net, Money::from_paise(-1));

        // Zero rate: value 0/1, net 0.
        let zero = call(&simple(0, 1, 1, 10_000)).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(zero.net, Money::from_paise(0));
        assert_eq!((zero.value.numer(), zero.value.denom()), (0, 1));
    }

    fn any_type() -> impl Strategy<Value = PricingType> {
        prop_oneof![
            Just(PricingType::FixedMcx),
            Just(PricingType::UnfixedMcxLater),
            Just(PricingType::Outright),
            Just(PricingType::SpotUsd),
        ]
    }

    proptest! {
        #[test]
        fn spot_proptest_no_panic(
            ty in any_type(),
            qty in any::<i64>(),
            s in any::<Option<i64>>(),
            p in any::<Option<i64>>(),
            f in any::<Option<i64>>(),
            d in any::<Option<i64>>(),
            a in any::<Option<i64>>(),
            b in any::<Option<i64>>(),
        ) {
            let mut t = PriceInput::new(ty, Qty::from_e4(qty));
            t.spot_usd_oz_e4 = s;
            t.spot_prem_usd_oz_e4 = p;
            t.fx_usd_inr_e4 = f;
            t.duty_inr_per_unit_paise = d.map(Money::from_paise);
            t.spot_const_a = a;
            t.spot_const_b = b;
            if let Ok(net) = call(&t) {
                prop_assert!(net.value.denom() > 0);
            }
        }

        #[test]
        fn spot_proptest_no_panic_small(
            qty in -100_000_000i64..100_000_000,
            s in -100_000_000i64..100_000_000,
            p in -1_000_000i64..1_000_000,
            f in 1i64..10_000_000,
            d in -10_000_000i64..10_000_000,
            a in 1i64..100_000_000,
            b in 1i64..100_000_000,
        ) {
            let mut t = simple(s, a, b, qty);
            t.spot_prem_usd_oz_e4 = Some(p);
            t.fx_usd_inr_e4 = Some(f);
            t.duty_inr_per_unit_paise = Some(Money::from_paise(d));
            if let Ok(net) = call(&t) {
                prop_assert!(net.value.denom() > 0);
            }
        }
    }
}
