//! U2.59 (M22): allocation-weight message body, peti and gold (FR-160, FR-161;
//! 04-lld/11-delta-v057-data.md §2–§3). Every test name contains `alloc_weight`, so
//! `cargo test -p toolaah-notify -- alloc_weight` selects them all.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use toolaah_notify::alloc_weight::{
    AllocBar, AllocParty, AllocWeightInput, Booked, alloc_weight_body,
};
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::Qty;

const THIRTY: Qty = Qty::from_e4(300_000);

fn bar(bar_no: &str, weight: i64) -> AllocBar<'_> {
    AllocBar {
        bar_no,
        weight: Qty::from_e4(weight),
    }
}

fn party<'a>(party_name: &'a str, booked: Booked, bars: &'a [AllocBar<'a>]) -> AllocParty<'a> {
    AllocParty {
        party_name,
        booked,
        bars,
    }
}

fn body(package_qty: Option<Qty>, parties: &[AllocParty<'_>]) -> Result<String, Error> {
    alloc_weight_body(&AllocWeightInput {
        package_qty,
        parties,
    })
}

fn ok(package_qty: Option<Qty>, parties: &[AllocParty<'_>]) -> String {
    match body(package_qty, parties) {
        Ok(text) => text,
        Err(e) => panic!("expected text, got {e:?}"),
    }
}

fn assert_validation(package_qty: Option<Qty>, parties: &[AllocParty<'_>]) {
    match body(package_qty, parties) {
        Ok(text) => panic!("expected VALIDATION, got text {text:?}"),
        Err(e) => {
            assert_eq!(e.code, ErrorCode::Validation, "{e:?}");
            assert!(e.detail.starts_with("alloc_weight: "), "{e:?}");
        }
    }
}

/// One peti party with bars of the given weights, numbered `B1`, `B2`, ...
fn peti_one(package_qty: Qty, count: u32, weights: &[i64]) -> String {
    let names: Vec<String> = (1..=weights.len()).map(|i| format!("B{i}")).collect();
    let bars: Vec<AllocBar<'_>> = names.iter().zip(weights).map(|(n, w)| bar(n, *w)).collect();
    ok(Some(package_qty), &[party("X", Booked::Peti(count), &bars)])
}

#[test]
fn alloc_weight_peti_party_lines_prd_example() {
    let a = [bar("A1", 302_500), bar("A2", 301_500)];
    let b = [bar("B1", 298_000)];
    let text = ok(
        Some(THIRTY),
        &[
            party("A", Booked::Peti(2), &a),
            party("B", Booked::Peti(1), &b),
        ],
    );
    assert_eq!(
        text,
        "A: 2 peti, booked 60, actual 60.4, EXTRA 0.4\n  A1 30.25 +0.25\n  A2 30.15 +0.15\nB: 1 peti, booked 30, actual 29.8, SHORT 0.2\n  B1 29.8 -0.20"
    );
}

#[test]
fn alloc_weight_per_bar_signed_diffs_ascii_minus() {
    let text = peti_one(THIRTY, 2, &[302_500, 299_000]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[1].ends_with(" +0.25"), "{text}");
    assert!(lines[2].ends_with(" -0.10"), "{text}");
    assert!(!text.contains('\u{2212}'), "{text}");
}

#[test]
fn alloc_weight_equal_gives_no_token() {
    let text = peti_one(THIRTY, 1, &[300_000]);
    assert_eq!(text, "X: 1 peti, booked 30, actual 30\n  B1 30 0.00");
    assert!(!text.contains("EXTRA") && !text.contains("SHORT"), "{text}");
    assert!(text.ends_with(" 0.00"), "{text}");
}

#[test]
fn alloc_weight_no_negative_mix() {
    let cases = [
        peti_one(THIRTY, 1, &[302_500]),
        peti_one(THIRTY, 1, &[298_000]),
        peti_one(THIRTY, 1, &[300_000]),
        peti_one(THIRTY, 2, &[]),
    ];
    for text in &cases {
        assert!(!text.contains("EXTRA -"), "{text}");
        assert!(!text.contains("SHORT -"), "{text}");
    }
    assert!(cases[0].contains(", EXTRA 0.25"), "{}", cases[0]);
    assert!(cases[1].contains(", SHORT 0.2"), "{}", cases[1]);
    assert_eq!(cases[3], "X: 2 peti, booked 60, actual 0, SHORT 60");
}

#[test]
fn alloc_weight_gold_extra_and_short() {
    let g = [bar("G1", 6_000), bar("G2", 4_100)];
    let text = ok(None, &[party("G", Booked::Qty(Qty::from_e4(10_000)), &g)]);
    assert_eq!(text, "G: booked 1, actual 1.01, EXTRA 0.01");

    let h = [bar("H1", 5_000), bar("H2", 4_000)];
    let k = [bar("K1", 20_000)];
    let text = ok(
        None,
        &[
            party(" H ", Booked::Qty(Qty::from_e4(10_000)), &h),
            party("K", Booked::Qty(Qty::from_e4(20_000)), &k),
        ],
    );
    assert_eq!(
        text,
        "H: booked 1, actual 0.9, SHORT 0.1\nK: booked 2, actual 2"
    );
    assert!(!text.contains("peti"), "{text}");
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(!text.contains("H1") && !text.contains("K1"), "{text}");
}

#[test]
fn alloc_weight_not_hardcoded_thirty() {
    let text = peti_one(Qty::from_e4(250_000), 2, &[251_000, 249_000]);
    assert_eq!(
        text,
        "X: 2 peti, booked 50, actual 50\n  B1 25.1 +0.10\n  B2 24.9 -0.10"
    );
}

#[test]
fn alloc_weight_two_dp_rounding_in_integers() {
    let text = peti_one(THIRTY, 3, &[300_050, 299_950, 300_049]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[1], "  B1 30.005 +0.01");
    assert_eq!(lines[2], "  B2 29.995 -0.01");
    assert_eq!(lines[3], "  B3 30.0049 0.00");
}

#[test]
fn alloc_weight_validation_errors() {
    let one = [bar("B1", 300_000)];
    let peti1 = Booked::Peti(1);
    let gold1 = Booked::Qty(Qty::from_e4(10_000));
    assert_validation(Some(THIRTY), &[]);
    assert_validation(None, &[]);
    assert_validation(Some(THIRTY), &[party("  ", peti1, &one)]);
    assert_validation(Some(THIRTY), &[party("X", peti1, &[bar(" ", 300_000)])]);
    assert_validation(Some(THIRTY), &[party("X", peti1, &[bar("B1", 0)])]);
    assert_validation(Some(THIRTY), &[party("X", peti1, &[bar("B1", -1)])]);
    assert_validation(Some(Qty::from_e4(0)), &[party("X", peti1, &one)]);
    assert_validation(Some(Qty::from_e4(-1)), &[party("X", peti1, &one)]);
    assert_validation(Some(THIRTY), &[party("X", Booked::Peti(0), &one)]);
    assert_validation(None, &[party("X", Booked::Qty(Qty::from_e4(0)), &one)]);
    assert_validation(None, &[party("X", Booked::Qty(Qty::from_e4(-5)), &one)]);
    assert_validation(None, &[party("X", peti1, &one)]);
    assert_validation(Some(THIRTY), &[party("X", gold1, &one)]);
}

#[test]
fn alloc_weight_validation_overflow() {
    let big = [bar("B1", i64::MAX), bar("B2", 1)];
    assert_validation(Some(THIRTY), &[party("X", Booked::Peti(1), &big)]);
    assert_validation(None, &[party("X", Booked::Qty(Qty::from_e4(1)), &big)]);
    let one = [bar("B1", 300_000)];
    assert_validation(
        Some(Qty::from_e4(i64::MAX)),
        &[party("X", Booked::Peti(2), &one)],
    );
}

#[test]
fn alloc_weight_validation_text_over_cap_not_truncated() {
    let name = "N".repeat(4_100);
    let one = [bar("B1", 10_000)];
    assert_validation(
        None,
        &[party(&name, Booked::Qty(Qty::from_e4(10_000)), &one)],
    );

    let bars: Vec<AllocBar<'_>> = (0..400).map(|_| bar("B1", 300_000)).collect();
    assert_validation(Some(THIRTY), &[party("X", Booked::Peti(400), &bars)]);
}
