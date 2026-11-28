//! U1.13 M08 tax tests: AT-FR-59-a, port compatibility, typed errors, no-panic
//! proptest (FR-59, FR-45; 03-hld-modules §2 M08).

mod tax {
    use proptest::prelude::*;
    use toolaah_ports::{MockTax, Side, Tax, TaxErr, TaxLines, TaxProfile};
    use toolaah_tax::tax::TaxCalc;
    use toolaah_types::Money;

    fn lines(gst: i64, tds: i64, tcs: i64) -> TaxLines {
        TaxLines::new(
            Money::from_paise(gst),
            Money::from_paise(tds),
            Money::from_paise(tcs),
        )
    }

    fn run(side: Side, taxable: i64, bp: i32) -> Result<TaxLines, TaxErr> {
        TaxCalc.tax(side, Money::from_paise(taxable), &TaxProfile::new(bp))
    }

    fn via<T: Tax + ?Sized>(t: &T, side: Side, taxable: i64, bp: i32) -> Result<TaxLines, TaxErr> {
        t.tax(side, Money::from_paise(taxable), &TaxProfile::new(bp))
    }

    #[test]
    fn tax_at_fr_59_a() {
        // FR-59 / GC-09: sell 100 000 INR at 0.10% -> GST 3 000, TDS 100, TCS 0.
        assert_eq!(
            run(Side::Sell, 10_000_000, 10),
            Ok(lines(300_000, 10_000, 0))
        );
        // Buy at 0.05% -> TDS 50 only.
        assert_eq!(run(Side::Buy, 10_000_000, 5), Ok(lines(0, 5_000, 0)));
        assert_eq!(run(Side::Buy, 10_000_000, 10), Ok(lines(0, 10_000, 0)));
        // GC-11: taxable 17 954 697 INR -> GST 538 641, TDS 17 955 (17 954.697 up).
        assert_eq!(
            run(Side::Sell, 1_795_469_700, 10),
            Ok(lines(53_864_100, 1_795_500, 0))
        );
        // .50 up on TDS (FR-45): 10.49 -> 10, 10.50 -> 11, 10.51 -> 11.
        assert_eq!(run(Side::Buy, 1_049_000, 10), Ok(lines(0, 1_000, 0)));
        assert_eq!(run(Side::Buy, 1_050_000, 10), Ok(lines(0, 1_100, 0)));
        assert_eq!(run(Side::Buy, 1_051_000, 10), Ok(lines(0, 1_100, 0)));
        // .50 up on GST: 1.50 -> 2, 1.4949 -> 1.
        assert_eq!(run(Side::Sell, 5_000, 0), Ok(lines(200, 0, 0)));
        assert_eq!(run(Side::Sell, 4_983, 0), Ok(lines(100, 0, 0)));
        // TDS on the pre-GST value: 10 000, never 10 300.
        let pre = run(Side::Sell, 10_000_000, 10).map(|l| l.tds);
        assert_eq!(pre, Ok(Money::from_paise(10_000)));
        assert_ne!(pre, Ok(Money::from_paise(10_300)));
        // Negative taxable rounds away from zero (FR-67 reversals).
        assert_eq!(run(Side::Sell, -5_000, 0), Ok(lines(-200, 0, 0)));
    }

    #[test]
    fn tax_implements_port_against_mock() {
        let want = Ok(lines(300_000, 10_000, 0));
        let calc: &dyn Tax = &TaxCalc;
        assert_eq!(via(calc, Side::Sell, 10_000_000, 10), want);

        let mut mock = MockTax::new();
        mock.expect_tax()
            .times(2)
            .returning(|side, taxable, profile| TaxCalc.tax(side, taxable, profile));
        assert_eq!(
            Tax::tax(
                &mock,
                Side::Sell,
                Money::from_paise(10_000_000),
                &TaxProfile::new(10)
            ),
            want
        );
        assert_eq!(
            via(&mock, Side::Sell, 10_000_000, 10),
            via(&TaxCalc, Side::Sell, 10_000_000, 10)
        );
    }

    #[test]
    fn tax_errors_typed_zero_writes() {
        for bp in [-1, 10_001, i32::MIN, i32::MAX] {
            for side in [Side::Buy, Side::Sell] {
                let profile = TaxProfile::new(bp);
                let before = profile;
                assert_eq!(
                    TaxCalc.tax(side, Money::from_paise(10_000_000), &profile),
                    Err(TaxErr::UnknownProfile)
                );
                assert_eq!(profile, before);
            }
        }
        for bp in [0, 10_000] {
            for side in [Side::Buy, Side::Sell] {
                assert!(run(side, 10_000_000, bp).is_ok());
            }
        }
        assert_eq!(run(Side::Buy, 10_000_000, 0), Ok(lines(0, 0, 0)));
        assert_eq!(
            run(Side::Buy, 10_000_000, 10_000),
            Ok(lines(0, 10_000_000, 0))
        );
    }

    fn side() -> impl Strategy<Value = Side> {
        prop_oneof![Just(Side::Buy), Just(Side::Sell)]
    }

    fn within_half_rupee(line: Money, taxable: i64, bp: i32) -> bool {
        let diff = i128::from(line.paise()) * 10_000 - i128::from(taxable) * i128::from(bp);
        diff.abs() <= 50 * 10_000
    }

    proptest! {
        #[test]
        fn tax_proptest_no_panic(taxable in any::<i64>(), bp in any::<i32>(), s in side()) {
            let out = run(s, taxable, bp);
            if (0..=10_000).contains(&bp) {
                prop_assert!(out.is_ok());
            }
            if let Ok(l) = out {
                prop_assert_eq!(l.tcs, Money::from_paise(0));
                if s == Side::Buy {
                    prop_assert_eq!(l.gst, Money::from_paise(0));
                } else {
                    prop_assert!(within_half_rupee(l.gst, taxable, 300));
                }
                prop_assert_eq!(l.gst.paise() % 100, 0);
                prop_assert_eq!(l.tds.paise() % 100, 0);
                prop_assert!(within_half_rupee(l.tds, taxable, bp));
            }
        }

        #[test]
        fn tax_proptest_valid_rate_always_ok(taxable in any::<i64>(), bp in 0..=10_000i32, s in side()) {
            prop_assert!(run(s, taxable, bp).is_ok());
        }
    }
}
