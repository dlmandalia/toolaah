//! U2.63 (M23): `parse_net_fix`, the FR-163 `net_fix` reply `<MCX> <PREM>` in rupees; every other
//! text is 2032 `NET_FIX_INVALID`, HTTP 400 (04-lld/12-delta-v061-api.md §1, §5). Every test name
//! starts with `net_fix_`, so `-- net_fix` selects them all.

use proptest::prelude::*;
use toolaah_types::Money;
use toolaah_wa_parse::net_fix::{
    CODE, CODE_NUM, HELP_TEXT, HTTP_STATUS, NetFix, NetFixErr, parse_net_fix,
};

fn fix(mcx: i64, prem: i64, rate: i64) -> NetFix {
    NetFix {
        mcx: Money::from_paise(mcx),
        prem: Money::from_paise(prem),
        rate: Money::from_paise(rate),
    }
}

fn assert_invalid(text: &str) {
    match parse_net_fix(text) {
        Err(e @ NetFixErr::Invalid) => {
            assert_eq!(e.code_num(), 2032, "case {text:?}");
            assert_eq!(e.code(), "NET_FIX_INVALID", "case {text:?}");
            assert_eq!(e.http_status(), 400, "case {text:?}");
        }
        other => panic!("{text:?} should be 2032, got {other:?}"),
    }
}

#[test]
fn net_fix_plain_digits() {
    assert_eq!(
        parse_net_fix("152000 500"),
        Ok(fix(15_200_000, 50_000, 15_250_000))
    );
}

#[test]
fn net_fix_grouped_negative_premium() {
    let got = parse_net_fix("1,52,000 -400").map(|f| f.rate);
    assert_eq!(got, Ok(Money::from_paise(15_160_000)));
    assert_eq!(
        parse_net_fix("1,52,000 -400"),
        Ok(fix(15_200_000, -40_000, 15_160_000))
    );
}

#[test]
fn net_fix_paise_and_plus_zero() {
    assert_eq!(
        parse_net_fix("1,52,000.50 +0"),
        Ok(fix(15_200_050, 0, 15_200_050))
    );
}

#[test]
fn net_fix_outer_whitespace_and_tabs() {
    assert_eq!(
        parse_net_fix("  152000\t\t+500.25 \n"),
        Ok(fix(15_200_000, 50_025, 15_250_025))
    );
    assert_eq!(
        parse_net_fix("12,34,567 1,000"),
        Ok(fix(123_456_700, 100_000, 123_556_700))
    );
}

#[test]
fn net_fix_rate_bounds() {
    // 1 paise and 1e9 paise are the 0214 CHECK limits.
    assert_eq!(parse_net_fix("0.01 0"), Ok(fix(1, 0, 1)));
    assert_eq!(
        parse_net_fix("10000000 0"),
        Ok(fix(1_000_000_000, 0, 1_000_000_000))
    );
    assert_eq!(parse_net_fix("100 -99.99"), Ok(fix(10_000, -9_999, 1)));
}

#[test]
fn net_fix_rejects_are_2032() {
    let long = format!("152000 {}", "0".repeat(58));
    assert_eq!(long.len(), 65);
    for text in [
        "",
        "   ",
        "152000",
        "152000 500 1",
        "@152000 500",
        "1.5 2",
        "1e5 0",
        "abc 1",
        "100 -100",
        "10000001 0",
        long.as_str(),
        "152000 ५००",
        "0 500",
        "-152000 500",
        "+152000 500",
        "0152000 500",
        "15,2000 500",
        "1,5,2000 500",
        "152,000 500",
        "1,52,000 +-5",
        "152000 +",
        "152000 500.5",
        "152000 500.",
        "152000 .50",
        "152000 1,00",
        "152000,500",
        "99999999999999999999 0",
        "100 -200",
    ] {
        assert_invalid(text);
    }
}

#[test]
fn net_fix_constants() {
    assert_eq!(CODE_NUM, 2032);
    assert_eq!(CODE, "NET_FIX_INVALID");
    assert_eq!(HTTP_STATUS, 400);
    assert_eq!(NetFixErr::Invalid.help_text(), HELP_TEXT);
    assert!(HELP_TEXT.is_ascii() && !HELP_TEXT.is_empty());
}

#[test]
fn net_fix_help_text_never_echoes_input() {
    for text in ["<script>9 9 9", "abc 1", "10000001 0"] {
        assert_invalid(text);
        assert!(!HELP_TEXT.contains(text), "help text echoes {text:?}");
    }
}

proptest! {
    #[test]
    fn net_fix_round_trip_whole_rupees(mcx in 1_i64..=9_000_000, prem in -100_000_i64..=100_000) {
        let text = format!("{mcx} {prem}");
        let rate = mcx * 100 + prem * 100;
        let got = parse_net_fix(&text);
        if (1..=1_000_000_000).contains(&rate) {
            prop_assert_eq!(got, Ok(fix(mcx * 100, prem * 100, rate)));
        } else {
            prop_assert_eq!(got, Err(NetFixErr::Invalid));
        }
    }

    #[test]
    fn net_fix_never_panics(text in ".{0,80}") {
        let _ = parse_net_fix(&text);
    }
}
