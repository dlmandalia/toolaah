//! U2.42 M08 payable tests: AT-FR-130-a/b/c, data §2 goldens, overflow bound,
//! G18 typed errors and no-panic proptest (FR-45, FR-59, FR-130; G13, G18;
//! 04-lld/06-delta-v032-data.md §2).

mod payable {
    use proptest::prelude::*;
    use toolaah_tax::payable::{PayableError, payable};

    /// Highest bill that fits at the default 1000 ppm (data §2 overflow bound).
    const MAX_BILL_1000_PPM: i64 = 8_954_730_132_868_714_417;

    /// Serial 111 bill: 153 452 x 955 INR = 146 546 660 INR, in paise.
    const SERIAL_111_PAISE: i64 = 14_654_666_000;

    /// Serial 111 gross: 150 943 059.80 INR rounds to 150 943 060 INR.
    const SERIAL_111_GROSS_PAISE: i64 = 15_094_306_000;

    /// Serial 111 TDS at 0.1%: 146 546.66 INR rounds to 146 547 INR.
    const SERIAL_111_TDS_1000_PAISE: i64 = 14_654_700;

    /// Serial 111 TDS at 0.05%: 73 273.33 INR rounds to 73 273 INR.
    const SERIAL_111_TDS_500_PAISE: i64 = 7_327_300;

    #[test]
    fn at_fr_130_a() {
        // Serial 111: payable INR 15,07,96,513.
        assert_eq!(payable(14_654_666_000, 1000), Ok(15_079_651_300));
    }

    #[test]
    fn at_fr_130_b() {
        // Bill 153 452 x 955 INR, in paise.
        let bill_inr: i64 = 153_452 * 955;
        assert_eq!(bill_inr, 146_546_660);
        assert_eq!(bill_inr * 100, SERIAL_111_PAISE);
        // Gross and TDS each round to whole INR, .50 up, then payable = gross - tds.
        assert_eq!(SERIAL_111_GROSS_PAISE, 150_943_060 * 100);
        assert_eq!(SERIAL_111_TDS_1000_PAISE, 146_547 * 100);
        let want = SERIAL_111_GROSS_PAISE - SERIAL_111_TDS_1000_PAISE;
        assert_eq!(want, (150_943_060 - 146_547) * 100);
        assert_eq!(payable(SERIAL_111_PAISE, 1000), Ok(want));
        assert_eq!(payable(SERIAL_111_PAISE, 1000), Ok(15_079_651_300));
    }

    #[test]
    fn at_fr_130_c() {
        // Party override 0.05% (FR-59).
        assert_eq!(payable(14_654_666_000, 500), Ok(15_086_978_700));
        let diff = SERIAL_111_TDS_1000_PAISE - SERIAL_111_TDS_500_PAISE;
        assert_eq!(diff, 14_654_700 - 7_327_300);
        assert_eq!(
            payable(SERIAL_111_PAISE, 500),
            payable(SERIAL_111_PAISE, 1000).map(|p| p + diff)
        );
    }

    #[test]
    fn payable_four_goldens_paise() {
        // (bill_paise, tds_ppm, payable_paise) from data §2.
        let goldens: [(i64, u32, i64); 4] = [
            (14_654_666_000, 1000, 15_079_651_300),
            (58_000, 1000, 59_600),
            (8_954_730_132_868_714_417, 1000, 9_214_417_306_721_907_100),
            (14_654_666_000, 500, 15_086_978_700),
        ];
        for (bill, ppm, want) in goldens {
            let got = payable(bill, ppm);
            assert_eq!(got, Ok(want), "bill {bill} ppm {ppm}");
            assert_eq!(got.map(|p| p % 100), Ok(0), "bill {bill} ppm {ppm}");
        }
    }

    #[test]
    fn payable_overflow_bound() {
        assert_eq!(
            payable(8_954_730_132_868_714_417, 1000),
            Ok(9_214_417_306_721_907_100)
        );
        assert_eq!(
            payable(8_954_730_132_868_714_418, 1000),
            Err(PayableError::Overflow)
        );
        // Payable alone would fit, but gross does not.
        assert_eq!(payable(i64::MAX, 1_000_000), Err(PayableError::Overflow));
    }

    #[test]
    fn g18_invalid_input_if_bill_paise_lt_0() {
        assert_eq!(payable(-1, 1000), Err(PayableError::InvalidInput));
        assert_eq!(payable(i64::MIN, 1000), Err(PayableError::InvalidInput));
        assert_eq!(payable(0, 1000), Ok(0));
    }

    #[test]
    fn g18_invalid_input_if_tds_ppm_gt_1_000_000() {
        assert_eq!(payable(58_000, 1_000_001), Err(PayableError::InvalidInput));
        assert_eq!(payable(58_000, u32::MAX), Err(PayableError::InvalidInput));
        assert_eq!(payable(58_000, 1_000_000), Ok(59_700 - 58_000));
    }

    /// Gross in paise per data §2, computed in the test in `i128`.
    fn gross(b: i64) -> i128 {
        (i128::from(b) * 103 + 5_000) / 10_000 * 100
    }

    proptest! {
        #[test]
        fn g18_no_panic_on_bad_input(b in any::<i64>(), ppm in any::<u32>()) {
            let out = payable(b, ppm);
            if b < 0 || ppm > 1_000_000 {
                prop_assert_eq!(out, Err(PayableError::InvalidInput));
            } else if b <= MAX_BILL_1000_PPM {
                prop_assert!(out.is_ok());
                if let Ok(p) = out {
                    prop_assert_eq!(p % 100, 0);
                    prop_assert!(p >= 0);
                    prop_assert!(i128::from(p) <= gross(b));
                }
            }
        }

        #[test]
        fn payable_valid_input_ok(b in 0..=MAX_BILL_1000_PPM, ppm in 0..=1_000_000u32) {
            let out = payable(b, ppm);
            prop_assert!(out.is_ok());
            if let Ok(p) = out {
                prop_assert_eq!(p % 100, 0);
                prop_assert!(p >= 0);
                prop_assert!(i128::from(p) <= gross(b));
            }
        }
    }

    /// CR-105 reconcile tests (ADR-031 §3): payable is the printed invoice
    /// grand total; WARN only when the round-once gross differs by > 100 paise.
    mod reconcile {
        use super::{SERIAL_111_GROSS_PAISE, SERIAL_111_PAISE, gross};
        use proptest::prelude::*;
        use toolaah_tax::payable::{
            PayableError, PayableWarn, PrintedPayable, payable, reconcile_printed,
        };

        /// Bill 580 INR: gross 597 INR (data §2 golden).
        const BILL: i64 = 58_000;

        /// Round-once gross of `BILL`.
        const GROSS: i64 = 59_700;

        fn ok(printed: i64, warn: Option<i64>) -> Result<PrintedPayable, PayableError> {
            Ok(PrintedPayable {
                payable_paise: printed,
                gross_paise: GROSS,
                warn: warn.map(|diff_paise| PayableWarn { diff_paise }),
            })
        }

        #[test]
        fn cr_105_diff_0_no_warn() {
            assert_eq!(reconcile_printed(BILL, Some(59_700)), ok(59_700, None));
        }

        #[test]
        fn cr_105_diff_100_no_warn() {
            assert_eq!(reconcile_printed(BILL, Some(59_800)), ok(59_800, None));
            assert_eq!(reconcile_printed(BILL, Some(59_600)), ok(59_600, None));
        }

        #[test]
        fn cr_105_diff_101_warns_printed_wins() {
            assert_eq!(
                reconcile_printed(BILL, Some(59_801)),
                ok(59_801, Some(-101))
            );
            assert_eq!(reconcile_printed(BILL, Some(59_599)), ok(59_599, Some(101)));
        }

        #[test]
        fn cr_105_large_diff_warns_not_error() {
            assert_eq!(reconcile_printed(BILL, Some(0)), ok(0, Some(GROSS)));
        }

        #[test]
        fn cr_105_missing_printed_total() {
            assert_eq!(
                reconcile_printed(BILL, None),
                Err(PayableError::MissingPrintedTotal)
            );
            // Missing is checked before negative inputs.
            assert_eq!(
                reconcile_printed(-1, None),
                Err(PayableError::MissingPrintedTotal)
            );
        }

        #[test]
        fn cr_105_bad_input() {
            assert_eq!(
                reconcile_printed(-1, Some(0)),
                Err(PayableError::InvalidInput)
            );
            assert_eq!(
                reconcile_printed(0, Some(-1)),
                Err(PayableError::InvalidInput)
            );
            assert_eq!(
                reconcile_printed(i64::MAX, Some(0)),
                Err(PayableError::Overflow)
            );
            // Negative inputs are checked before overflow.
            assert_eq!(
                reconcile_printed(i64::MAX, Some(-1)),
                Err(PayableError::InvalidInput)
            );
        }

        #[test]
        fn cr_105_round_once_unchanged_whole_rupee() {
            for (bill, want) in [(BILL, GROSS), (SERIAL_111_PAISE, SERIAL_111_GROSS_PAISE)] {
                let got = reconcile_printed(bill, Some(want)).map(|r| r.gross_paise);
                assert_eq!(got, Ok(want), "bill {bill}");
                assert_eq!(payable(bill, 0), Ok(want), "bill {bill}");
            }
        }

        proptest! {
            #[test]
            fn cr_105_no_panic_printed_wins(
                b in any::<i64>(),
                printed in proptest::option::of(any::<i64>()),
            ) {
                if let Ok(r) = reconcile_printed(b, printed) {
                    prop_assert_eq!(Some(r.payable_paise), printed);
                    prop_assert_eq!(i128::from(r.gross_paise), gross(b));
                    let diff = i128::from(r.gross_paise) - i128::from(r.payable_paise);
                    prop_assert_eq!(r.warn.is_some(), diff.abs() > 100);
                    if let Some(w) = r.warn {
                        prop_assert_eq!(i128::from(w.diff_paise), diff);
                    }
                }
            }

            #[test]
            fn cr_105_near_gross_printed(
                b in 0..=1_000_000_000_000i64,
                delta in -300..=300i64,
            ) {
                let g = gross(b) as i64;
                let printed = g + delta;
                let out = reconcile_printed(b, Some(printed));
                if printed < 0 {
                    prop_assert_eq!(out, Err(PayableError::InvalidInput));
                } else {
                    let want = PrintedPayable {
                        payable_paise: printed,
                        gross_paise: g,
                        warn: (delta.abs() > 100).then_some(PayableWarn { diff_paise: -delta }),
                    };
                    prop_assert_eq!(out, Ok(want));
                }
            }
        }
    }
}
