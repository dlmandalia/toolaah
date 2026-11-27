//! U1.11 (M07): whole-INR rounding, .50 up, and the round-off line (FR-45).
//!
//! Every test name contains `round_inr` so the issue's nextest filter
//! `test(/round_inr/)` selects all of them.
#![forbid(unsafe_code)]

use proptest::prelude::*;
use toolaah_ports::{MockPricing, Pricing, PricingErr};
use toolaah_pricing::round_inr::{round_inr, round_off_line};
use toolaah_types::{ExactMoney, Money, Qty, Rounded, TypesError, value_at_rate};

/// Exactly `n / d` paise (`d > 0`), built the only public way.
fn exact(n: i64, d: i64) -> Result<ExactMoney, TypesError> {
    value_at_rate(Qty::from_e4(n), Money::from_paise(1), Qty::from_e4(d))
}

/// `round_off_line` result as `(rounded, round_off)` paise.
fn line(paise: i64) -> Result<(i64, i64), PricingErr> {
    round_off_line(Money::from_paise(paise)).map(|r| (r.rounded.paise(), r.round_off.paise()))
}

/// `round_inr` of `n / d` paise, in paise.
fn rupees(n: i64, d: i64) -> Result<i64, PricingErr> {
    let value = exact(n, d).map_err(|_| PricingErr::BadPricingType)?;
    round_inr(value).map(Money::paise)
}

#[test]
fn round_inr_at_fr_45_a() -> Result<(), PricingErr> {
    // Final lines 10.49 / 10.50 / 10.51 -> 10 / 11 / 11 rupees (FR-45, 07-test-plan row 07).
    assert_eq!(rupees(1049, 1)?, 1000);
    assert_eq!(rupees(1050, 1)?, 1100);
    assert_eq!(rupees(1051, 1)?, 1100);
    // Round-off line: -0.49 / +0.50 / +0.49.
    assert_eq!(line(1049)?, (1000, -49));
    assert_eq!(line(1050)?, (1100, 50));
    assert_eq!(line(1051)?, (1100, 49));
    assert_eq!(line(1000)?, (1000, 0));
    // Sub-paise mid-step values keep full precision until the one final round.
    assert_eq!(rupees(10494, 10)?, 1000);
    assert_eq!(rupees(10495, 10)?, 1000);
    assert_eq!(rupees(104999, 100)?, 1000);
    assert_eq!(rupees(1050, 1)?, 1100);
    // Negative amounts round away from zero.
    assert_eq!(rupees(-1050, 1)?, -1100);
    assert_eq!(rupees(-1049, 1)?, -1000);
    assert_eq!(line(-1050)?, (-1100, -50));
    assert_eq!(line(-1049)?, (-1000, 49));
    Ok(())
}

#[test]
fn round_inr_implements_port_against_mock() -> Result<(), TypesError> {
    // The free function has exactly the port method's signature.
    let as_port: fn(ExactMoney) -> Result<Money, PricingErr> = round_inr;
    let mut mock = MockPricing::new();
    mock.expect_round_inr().returning(round_inr);
    let port: &dyn Pricing = &mock;
    for (n, d) in [(1049, 1), (1050, 1), (1051, 1), (10494, 10), (104999, 100)] {
        let value = exact(n, d)?;
        assert_eq!(port.round_inr(value), as_port(value));
        assert_eq!(port.round_inr(value), round_inr(value));
    }
    Ok(())
}

#[test]
fn round_inr_errors_typed_zero_writes() -> Result<(), TypesError> {
    let cases: [(i64, i64, i64); 4] = [
        (i64::MAX - 50, 9_223_372_036_854_775_800, 43),
        (i64::MIN + 50, -9_223_372_036_854_775_800, -42),
        (i64::MAX, 9_223_372_036_854_775_800, -7),
        (i64::MIN, -9_223_372_036_854_775_800, 8),
    ];
    for (paise, rounded, round_off) in cases {
        let input = Money::from_paise(paise);
        let before = input;
        let got = round_off_line(input);
        assert_eq!(
            got,
            Ok(Rounded {
                rounded: Money::from_paise(rounded),
                round_off: Money::from_paise(round_off),
            })
        );
        assert_eq!(input, before);

        let value = exact(paise, 1)?;
        let before = value;
        assert_eq!(round_inr(value), Ok(Money::from_paise(rounded)));
        assert_eq!(value, before);
    }
    Ok(())
}

#[test]
fn round_inr_hot_path_100pct_lines() -> Result<(), PricingErr> {
    // Drives every line of src/round_inr/; the line figure is in evidence/U1.11.
    assert_eq!(rupees(1050, 1)?, 1100);
    assert_eq!(line(1050)?, (1100, 50));
    Ok(())
}

/// Checks the FR-45 invariants on one `round_inr` result for `numer / denom`.
fn check_exact(
    numer: i128,
    denom: i128,
    got: Result<Money, PricingErr>,
) -> Result<(), TestCaseError> {
    let Ok(rounded) = got else {
        prop_assert_eq!(got, Err(PricingErr::Overflow));
        return Ok(());
    };
    let r = i128::from(rounded.paise());
    prop_assert_eq!(r % 100, 0);
    let diff = r * denom - numer;
    prop_assert!(diff.abs() <= 50 * denom);
    if diff.abs() == 50 * denom {
        // Exactly halfway: away from zero.
        prop_assert_eq!(diff.signum(), numer.signum());
    }
    Ok(())
}

proptest! {
    #[test]
    fn round_inr_proptest_no_panic(
        paise in any::<i64>(),
        n in any::<i64>(),
        d in prop_oneof![1..=1_000i64, 1..=i64::MAX],
    ) {
        let got = round_off_line(Money::from_paise(paise));
        match got {
            Ok(r) => {
                let (rounded, off) = (r.rounded.paise(), r.round_off.paise());
                prop_assert_eq!(rounded % 100, 0);
                prop_assert_eq!(i128::from(rounded) - i128::from(off), i128::from(paise));
                prop_assert!(off.abs() <= 50);
                if (paise % 100).abs() == 50 {
                    prop_assert_eq!(off.signum(), paise.signum());
                }
            }
            Err(e) => prop_assert_eq!(e, PricingErr::Overflow),
        }
        // Consistency with the exact path at m/1 (requirement 5).
        let whole = exact(paise, 1).map_err(|e| TestCaseError::fail(format!("{e}")))?;
        check_exact(whole.numer(), whole.denom(), round_inr(whole))?;
        prop_assert_eq!(got.map(|r| r.rounded), round_inr(whole));

        let value = exact(n, d).map_err(|e| TestCaseError::fail(format!("{e}")))?;
        check_exact(value.numer(), value.denom(), round_inr(value))?;
    }
}
