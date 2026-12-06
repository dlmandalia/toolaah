//! U2.60 (M23): `parse_extra_short_settlement`, the three FR-162 Extra / Short Settlement
//! templates; every other text is 2029 `EXTRA_SHORT_SETTLEMENT_INVALID` (04-lld/11-delta-v057-api §3).
//! CR-065: `combined.rs` covers the v061 combined template (04-lld/12-delta-v061-api §6)
//! `inv {N} | {X} peti combined | net {EXTRA|SHORT} {kg} kg | {billed @rate | price diff @rate |
//! carry fwd}` through `parse_settlement_text` and `parse_extra_short_settlement`.
//! Every test name contains `extra_short_settlement`, so `-- extra_short_settlement` selects them all.

mod combined;

use std::time::{Duration, Instant};

use proptest::prelude::*;
use toolaah_types::Money;
use toolaah_wa_parse::extra_short_settlement::{
    CODE, CODE_NUM, ExtraShortSettlement, ExtraShortSettlementErr, HTTP_STATUS, SettlementKind,
    parse_extra_short_settlement,
};

type Parsed<'a> = Result<ExtraShortSettlement<'a>, ExtraShortSettlementErr>;

/// Calls the parser and checks the input text did not change (zero writes).
fn parsed(text: &str) -> Parsed<'_> {
    let before = text.to_owned();
    let out = parse_extra_short_settlement(text);
    assert_eq!(
        text, before,
        "parse_extra_short_settlement changed its text"
    );
    out
}

fn extra(paise: i64, inv: &str) -> ExtraShortSettlement<'_> {
    ExtraShortSettlement {
        kind: SettlementKind::ExtraBilled,
        rate: Some(Money::from_paise(paise)),
        invoice_no: Some(inv),
    }
}

fn price_diff(paise: i64) -> ExtraShortSettlement<'static> {
    ExtraShortSettlement {
        kind: SettlementKind::ShortPriceDiff,
        rate: Some(Money::from_paise(paise)),
        invoice_no: None,
    }
}

const CARRY_FWD: ExtraShortSettlement<'static> = ExtraShortSettlement {
    kind: SettlementKind::ShortCarryFwd,
    rate: None,
    invoice_no: None,
};

const INVALID: Parsed<'static> = Err(ExtraShortSettlementErr::Invalid);

/// The `format_rate_inr` rule from toolaah-docs (CR-037), re-implemented: whole rupees in
/// Indian grouping, `.dd` only when the paise part is not zero.
fn render_rate(paise: i64) -> String {
    let rupees = paise / 100;
    let frac = paise % 100;
    let tail = rupees % 1000;
    let mut rest = rupees / 1000;
    let mut groups = Vec::new();
    while rest > 0 {
        groups.push(rest % 100);
        rest /= 100;
    }
    let mut out = String::new();
    match groups.pop() {
        None => out.push_str(&tail.to_string()),
        Some(first) => {
            out.push_str(&first.to_string());
            while let Some(g) = groups.pop() {
                out.push_str(&format!(",{g:02}"));
            }
            out.push_str(&format!(",{tail:03}"));
        }
    }
    if frac != 0 {
        out.push_str(&format!(".{frac:02}"));
    }
    out
}

#[test]
fn extra_short_settlement_templates_accepted() {
    assert_eq!(
        parsed("Extra billed @1,52,000 inv 83"),
        Ok(extra(15_200_000, "83"))
    );
    assert_eq!(
        parsed("Short price diff @1,52,000"),
        Ok(price_diff(15_200_000))
    );
    assert_eq!(parsed("Short carry fwd"), Ok(CARRY_FWD));
    assert_eq!(
        parsed("Extra billed @950 inv INV/2026-27_0083.A"),
        Ok(extra(95_000, "INV/2026-27_0083.A"))
    );
}

#[test]
fn extra_short_settlement_case_and_whitespace_variants() {
    for text in [
        "EXTRA BILLED @1,52,000 INV 83",
        "extra billed @1,52,000 inv 83",
        "  Extra   billed\t@1,52,000 \t inv  83  ",
        "\r\n\tExtra billed @1,52,000 inv 83\n",
        "eXtRa BiLlEd @1,52,000 iNv 83",
    ] {
        assert_eq!(parsed(text), Ok(extra(15_200_000, "83")), "case {text:?}");
    }
    for text in [
        "SHORT CARRY FWD",
        "short\tcarry\t\tfwd",
        "  Short  Carry Fwd \n",
    ] {
        assert_eq!(parsed(text), Ok(CARRY_FWD), "case {text:?}");
    }
    for text in [
        "SHORT PRICE DIFF @1,52,000",
        " short\tprice  diff   @1,52,000\t",
    ] {
        assert_eq!(parsed(text), Ok(price_diff(15_200_000)), "case {text:?}");
    }
    // The invoice number comes back as written, as a slice of the input.
    let text = String::from("Extra billed @1 inv Ab-9");
    let out = parsed(&text).map(|s| s.invoice_no);
    assert_eq!(out, Ok(Some("Ab-9")));
    if let Ok(Some(inv)) = out {
        let range = text.as_bytes().as_ptr_range();
        assert!(
            range.contains(&inv.as_ptr()),
            "invoice_no is not a slice of the input"
        );
    }
}

#[test]
fn extra_short_settlement_kind_as_str() {
    assert_eq!(SettlementKind::ExtraBilled.as_str(), "EXTRA_BILLED");
    assert_eq!(SettlementKind::ShortCarryFwd.as_str(), "SHORT_CARRY_FWD");
    assert_eq!(SettlementKind::ShortPriceDiff.as_str(), "SHORT_PRICE_DIFF");
}

#[test]
fn extra_short_settlement_rate_grammar_accepted() {
    for (rate, paise) in [
        ("950", 95_000),
        ("52,000", 5_200_000),
        ("12,34,567", 123_456_700),
        ("1,52,000.50", 15_200_050),
        ("1", 100),
        ("0.01", 1),
        ("0.50", 50),
        ("999.99", 99_999),
        ("1,000", 100_000),
        ("1,00,000", 10_000_000),
        ("1,00,00,000", 1_000_000_000),
        ("92,23,37,20,36,85,47,758.07", i64::MAX),
    ] {
        assert_eq!(
            parsed(&format!("Short price diff @{rate}")),
            Ok(price_diff(paise)),
            "rate {rate:?}"
        );
        assert_eq!(
            parsed(&format!("Extra billed @{rate} inv 1")),
            Ok(extra(paise, "1")),
            "rate {rate:?}"
        );
    }
}

#[test]
fn extra_short_settlement_rate_grammar_rejected() {
    for rate in [
        "0",
        "0.00",
        "0,000",
        "152000",
        "1000",
        "152,000",
        "1,5,2000",
        "1,52,00",
        "1,520,000",
        "15,2000",
        ",152,000",
        "1,52,000,",
        "1,,52,000",
        "01,52,000",
        "0950",
        "00",
        "001",
        "+950",
        "-950",
        "950.",
        "950.5",
        "950.500",
        ".50",
        "950.5a",
        "1,52,000.5",
        "1.52,000",
        "1,52.000",
        "92,23,37,20,36,85,47,758.08",
        "9,22,33,72,03,68,54,77,580",
        "99,99,99,99,99,99,99,99,99,999",
        "",
        "abc",
        "1e3",
        "1_000",
        "1 000",
        "@950",
    ] {
        assert_eq!(
            parsed(&format!("Short price diff @{rate}")),
            INVALID,
            "rate {rate:?}"
        );
        assert_eq!(
            parsed(&format!("Extra billed @{rate} inv 83")),
            INVALID,
            "rate {rate:?}"
        );
    }
    // A space after `@`, or no `@` at all.
    assert_eq!(parsed("Short price diff @ 1,52,000"), INVALID);
    assert_eq!(parsed("Short price diff 1,52,000"), INVALID);
    assert_eq!(parsed("Extra billed 1,52,000 inv 83"), INVALID);
}

#[test]
fn extra_short_settlement_rejects_everything_else() {
    let long_inv = "9".repeat(33);
    let over_cap = format!("Short carry fwd{}", " ".repeat(242));
    assert_eq!(over_cap.len(), 257);
    let owned = [
        format!("Extra billed @1 inv {long_inv}"),
        over_cap,
        format!("{}Short carry fwd", " ".repeat(250)),
    ];
    let fixed = [
        "",
        "   ",
        "\t\r\n",
        "Short write off",
        "Short write off @1,52,000",
        "Extra short",
        "Extra billed",
        "Extra billed @1,52,000",
        "Extra billed inv 83",
        "Extra billed @1,52,000 inv",
        "Extra billed @1,52,000 83",
        "Extra billed inv 83 @1,52,000",
        "Short price diff",
        "Short carry",
        "Short carry fwd @1,52,000",
        "Short carry fwd now",
        "Short price diff @1,52,000 inv 83",
        "Short price diff @1,52,000 extra",
        "Extra billed @1,52,000 inv 83 extra",
        "Extra billed @1,52,000 inv 83 84",
        "Extra billed @1,52,000 invoice 83",
        "Extra bill @1,52,000 inv 83",
        "Extrabilled @1,52,000 inv 83",
        "Short carryfwd",
        "Short carry forward",
        "Shortcarry fwd",
        "Short cf",
        "Short\ncarry fwd",
        "Short carry\nfwd",
        "Extra billed @1,52,000 inv 8#3",
        "Extra billed @1,52,000 inv 8 3",
        "Extra billed @1,52,000 inv ८३",
        "Extra billed @१,५२,००० inv 83",
        "Ｓhort carry fwd",
        "Short carry fwd\u{a0}",
        "\u{a0}Short carry fwd",
        "Short\u{2003}carry fwd",
        "Short carry fwd.",
        "carry fwd",
        "price diff @1,52,000",
        "fwd carry short",
        "Extra billed @1,52,000 @1,52,000 inv 83",
    ];
    for text in owned.iter().map(String::as_str).chain(fixed) {
        assert_eq!(parsed(text), INVALID, "case {text:?}");
    }
    // 32 characters is the longest invoice number; 256 bytes is the cap.
    let inv32 = "9".repeat(32);
    let ok = format!("Extra billed @1 inv {inv32}");
    assert_eq!(parsed(&ok), Ok(extra(100, &inv32)));
    let at_cap = format!("Short carry fwd{}", " ".repeat(241));
    assert_eq!(at_cap.len(), 256);
    assert_eq!(parsed(&at_cap), Ok(CARRY_FWD));
}

#[test]
fn extra_short_settlement_err_is_2029_400() {
    let err = ExtraShortSettlementErr::Invalid;
    assert_eq!(err.code_num(), 2029);
    assert_eq!(err.code(), "EXTRA_SHORT_SETTLEMENT_INVALID");
    assert_eq!(err.http_status(), 400);
    assert_eq!(CODE_NUM, 2029);
    assert_eq!(CODE, "EXTRA_SHORT_SETTLEMENT_INVALID");
    assert_eq!(HTTP_STATUS, 400);
    assert_eq!(parsed("Short write off"), Err(err));
}

#[test]
fn extra_short_settlement_round_trip_format_rate_inr() {
    let mut values: Vec<i64> = vec![
        1,
        50,
        99,
        100,
        101,
        95_000,
        99_900,
        99_999,
        100_000,
        100_001,
        100_050,
        5_200_000,
        9_999_999,
        10_000_000,
        10_000_099,
        15_200_000,
        15_200_050,
        123_456_700,
        999_999_999,
        1_000_000_000,
        1_000_000_001,
        i64::MAX,
    ];
    let mut x: i64 = 7;
    while x < i64::MAX / 13 {
        values.push(x);
        x = x * 13 + 3;
    }
    for paise in values {
        let rate = render_rate(paise);
        assert_eq!(
            parsed(&format!("Short price diff @{rate}")),
            Ok(price_diff(paise)),
            "paise {paise} rendered {rate:?}"
        );
        let text = format!("Extra billed @{rate} inv 83");
        assert_eq!(
            parsed(&text),
            Ok(extra(paise, "83")),
            "paise {paise} rendered {rate:?}"
        );
    }
}

/// Words separated by single spaces, lowercased: the form a template prefix is checked on.
fn normalized(text: &str) -> String {
    text.split_ascii_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn any_text() -> impl Strategy<Value = String> {
    prop_oneof![
        any::<String>(),
        "(?s).{0,300}",
        "[ \\t]{0,3}(Extra|Short|extra|SHORT)[ \\t]{1,2}(billed|carry|price|write)[ \\t]{0,2}(fwd|diff|off|@[0-9,.]{0,12})?[ \\t]{0,2}(inv)?[ \\t]?[0-9A-Za-z/._-]{0,6}",
        "[ \\t]{0,2}(xtra billed|short|shorts carry fwd|extra|carry fwd|@1,000 inv 1) ?[a-z@0-9 ]{0,12}",
    ]
}

proptest! {
    #[test]
    fn extra_short_settlement_proptest_no_panic(text in any_text()) {
        match parsed(&text) {
            Ok(s) => {
                prop_assert!(text.len() <= 256 && text.is_ascii());
                prop_assert_eq!(s.rate.is_some(), s.kind != SettlementKind::ShortCarryFwd);
            }
            Err(err) => prop_assert_eq!(err, ExtraShortSettlementErr::Invalid),
        }
    }

    #[test]
    fn extra_short_settlement_proptest_other_prefix_invalid(text in any_text()) {
        let norm = normalized(&text);
        if !norm.starts_with("extra billed") && !norm.starts_with("short ") {
            prop_assert_eq!(parsed(&text), INVALID);
        }
    }

    #[test]
    fn extra_short_settlement_proptest_any_positive_rate(paise in 1..=i64::MAX) {
        let text = format!("Short price diff @{}", render_rate(paise));
        prop_assert_eq!(parsed(&text), Ok(price_diff(paise)));
    }
}

/// p99 of `runs` timed calls of the parser on `text`.
#[allow(clippy::disallowed_methods)] // A wall-clock budget, not domain time.
fn p99(text: &str, runs: usize) -> Duration {
    let mut times = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        let out = parse_extra_short_settlement(std::hint::black_box(text));
        times.push(start.elapsed());
        std::hint::black_box(out).ok();
    }
    times.sort_unstable();
    times.get(runs * 99 / 100).copied().unwrap_or(Duration::MAX)
}

#[test]
fn extra_short_settlement_latency_p99_under_5ms() {
    let inv32 = "A".repeat(32);
    let accept =
        format!(" \t EXTRA \t BILLED \t @92,23,37,20,36,85,47,758.07 \t INV \t {inv32} \t ");
    assert!(parsed(&accept).is_ok());
    let reject = format!("{}{}", "Extra billed @1,52,000 inv 83 ", "x".repeat(226));
    assert_eq!(reject.len(), 256);
    assert_eq!(parsed(&reject), INVALID);
    let budget = Duration::from_millis(5);
    let accept_p99 = p99(&accept, 10_000);
    let reject_p99 = p99(&reject, 10_000);
    assert!(accept_p99 <= budget, "accept p99 {accept_p99:?}");
    assert!(reject_p99 <= budget, "reject p99 {reject_p99:?}");
}

#[test]
fn extra_short_settlement_input_unchanged() {
    for text in [
        "Extra billed @1,52,000 inv 83",
        "Short carry fwd",
        "Short price diff @1,52,000",
        "Short write off",
        "",
    ] {
        let before = text.to_owned();
        let _ = parse_extra_short_settlement(text);
        assert_eq!(text, before);
    }
}
