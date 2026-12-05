//! CR-065: the v061 combined template (04-lld/12-delta-v061-api §6)
//! `inv {N} | {X} peti combined | net {EXTRA|SHORT} {kg} kg | {billed @rate | price diff @rate |
//! carry fwd}`, read by `parse_settlement_text` and projected by `parse_extra_short_settlement`.

use proptest::prelude::*;
use toolaah_types::Money;
use toolaah_wa_parse::extra_short_settlement::{
    CombinedSettlement, ExtraShortSettlement, ExtraShortSettlementErr, NetDirection,
    SettlementKind, SettlementText, parse_settlement_text,
};

use super::{INVALID, parsed};

/// The parser's `MAX_TEXT_BYTES`.
const MAX_TEXT_BYTES: usize = 256;

type Text<'a> = Result<SettlementText<'a>, ExtraShortSettlementErr>;

/// Calls `parse_settlement_text` and checks the input text did not change (zero writes).
fn text_parsed(text: &str) -> Text<'_> {
    let before = text.to_owned();
    let out = parse_settlement_text(text);
    assert_eq!(text, before, "parse_settlement_text changed its text");
    out
}

fn combined(
    invoice_no: Option<&str>,
    petis: u32,
    kg_e4: i64,
    kind: SettlementKind,
    paise: Option<i64>,
) -> CombinedSettlement<'_> {
    CombinedSettlement {
        invoice_no,
        petis,
        kg_e4,
        kind,
        rate: paise.map(Money::from_paise),
    }
}

/// Asserts `text` is the combined `want` from the new function and its projection from
/// `parse_extra_short_settlement`.
fn assert_combined(text: &str, want: CombinedSettlement<'_>) {
    assert_eq!(
        text_parsed(text),
        Ok(SettlementText::Combined(want)),
        "case {text:?}"
    );
    assert_eq!(
        parsed(text),
        Ok(ExtraShortSettlement {
            kind: want.kind,
            rate: want.rate,
            invoice_no: want.invoice_no,
        }),
        "case {text:?}"
    );
}

/// Asserts `text` is 2029 from both functions.
fn assert_invalid(text: &str) {
    assert_eq!(
        text_parsed(text),
        Err(ExtraShortSettlementErr::Invalid),
        "case {text:?}"
    );
    assert_eq!(parsed(text), INVALID, "case {text:?}");
    if let Err(err) = parsed(text) {
        assert_eq!(err.code_num(), 2029);
    }
}

const EXTRA: &str = "inv 83 | 2 peti combined | net EXTRA 0.2 kg | billed @1,53,000";
const PRICE_DIFF: &str = "inv 83 | 2 peti combined | net SHORT 0.2 kg | price diff @1,53,000";
const CARRY: &str = "inv 83 | 2 peti combined | net SHORT 0.2 kg | carry fwd";

#[test]
fn extra_short_settlement_combined_three_forms_accepted() {
    let inv = Some("83");
    assert_combined(
        EXTRA,
        combined(inv, 2, 2000, SettlementKind::ExtraBilled, Some(15_300_000)),
    );
    assert_combined(
        PRICE_DIFF,
        combined(
            inv,
            2,
            2000,
            SettlementKind::ShortPriceDiff,
            Some(15_300_000),
        ),
    );
    assert_combined(
        CARRY,
        combined(inv, 2, 2000, SettlementKind::ShortCarryFwd, None),
    );
}

#[test]
fn extra_short_settlement_combined_direction() {
    let base = combined(None, 1, 1, SettlementKind::ExtraBilled, Some(1));
    assert_eq!(base.direction(), NetDirection::Extra);
    for kind in [
        SettlementKind::ShortPriceDiff,
        SettlementKind::ShortCarryFwd,
    ] {
        let short = CombinedSettlement { kind, ..base };
        assert_eq!(short.direction(), NetDirection::Short);
    }
    assert_eq!(
        text_parsed(PRICE_DIFF).map(|t| match t {
            SettlementText::Combined(c) => Some(c.direction()),
            SettlementText::V057(_) => None,
        }),
        Ok(Some(NetDirection::Short))
    );
}

#[test]
fn extra_short_settlement_combined_inv_dash_is_none() {
    for (text, kind, paise) in [
        (EXTRA, SettlementKind::ExtraBilled, Some(15_300_000)),
        (PRICE_DIFF, SettlementKind::ShortPriceDiff, Some(15_300_000)),
        (CARRY, SettlementKind::ShortCarryFwd, None),
    ] {
        let dash = text.replacen("inv 83", "inv -", 1);
        assert_combined(&dash, combined(None, 2, 2000, kind, paise));
    }
    // A longer invoice number comes back as written, as a slice of the input.
    let text =
        String::from("inv INV/2026-27_0083.A | 1 peti combined | net SHORT 1 kg | carry fwd");
    assert_combined(
        &text,
        combined(
            Some("INV/2026-27_0083.A"),
            1,
            10_000,
            SettlementKind::ShortCarryFwd,
            None,
        ),
    );
    if let Ok(SettlementText::Combined(c)) = text_parsed(&text) {
        let range = text.as_bytes().as_ptr_range();
        assert!(
            c.invoice_no
                .is_some_and(|inv| range.contains(&inv.as_ptr()))
        );
    }
}

#[test]
fn extra_short_settlement_combined_case_and_whitespace_variants() {
    let extra = combined(
        Some("83"),
        2,
        2000,
        SettlementKind::ExtraBilled,
        Some(15_300_000),
    );
    for text in [
        "INV 83 | 2 PETI COMBINED | NET EXTRA 0.2 KG | BILLED @1,53,000",
        "inv 83 | 2 peti combined | net extra 0.2 kg | billed @1,53,000",
        "inv\t83\t|\t2\tpeti\tcombined\t|\tnet\tEXTRA\t0.2\tkg\t|\tbilled\t@1,53,000",
        "  inv   83 |  2  peti   combined|net EXTRA  0.2 kg|   billed    @1,53,000  ",
        "inv 83|2 peti combined|net EXTRA 0.2 kg|billed @1,53,000",
        "\r\n\t inv 83 | 2 peti combined | net EXTRA 0.2 kg | billed @1,53,000 \n",
    ] {
        assert_combined(text, extra);
    }
    let carry = combined(Some("83"), 2, 2000, SettlementKind::ShortCarryFwd, None);
    for text in [
        "inv 83|2 peti combined|net short 0.2 kg|carry fwd",
        "INV 83 | 2 PETI COMBINED | NET SHORT 0.2 KG | CARRY FWD",
        " iNv 83 \t|\t 2 PeTi CoMbInEd | nEt ShOrT 0.2 Kg | CaRrY  fWd\t",
    ] {
        assert_combined(text, carry);
    }
    let price_diff = combined(
        Some("83"),
        2,
        2000,
        SettlementKind::ShortPriceDiff,
        Some(15_300_000),
    );
    for text in [
        "inv 83|2 peti combined|net short 0.2 kg|price diff @1,53,000",
        "INV 83 | 2 PETI COMBINED | NET SHORT 0.2 KG | PRICE  DIFF\t@1,53,000",
    ] {
        assert_combined(text, price_diff);
    }
}

fn carry_kg(kg: &str) -> String {
    format!("inv 83 | 2 peti combined | net SHORT {kg} kg | carry fwd")
}

#[test]
fn extra_short_settlement_combined_kg_grammar() {
    for (kg, e4) in [
        ("1", 10_000),
        ("0.2", 2000),
        ("0.2000", 2000),
        ("30.25", 302_500),
        ("60.4", 604_000),
        ("0.0001", 1),
        ("99999.9999", 999_999_999),
        ("100000", 1_000_000_000),
        ("100000.0000", 1_000_000_000),
    ] {
        assert_combined(
            &carry_kg(kg),
            combined(Some("83"), 2, e4, SettlementKind::ShortCarryFwd, None),
        );
    }
    for kg in [
        "0",
        "0.0",
        "0.0000",
        ".5",
        "5.",
        "0.12345",
        "01.5",
        "00.5",
        "-0.2",
        "+0.2",
        "1,000",
        "100000.0001",
        "100001",
        "99999999999999999999",
        "1e3",
        "1.2.3",
        "0x10",
        "0.2kg",
    ] {
        assert_invalid(&carry_kg(kg));
    }
    assert_invalid("inv 83 | 2 peti combined | net SHORT 0.2kg | carry fwd");
}

#[test]
fn extra_short_settlement_combined_peti_grammar() {
    let at = |x: &str| format!("inv 83 | {x} peti combined | net SHORT 0.2 kg | carry fwd");
    for (x, petis) in [("1", 1), ("12", 12), ("4294967295", u32::MAX)] {
        assert_combined(
            &at(x),
            combined(Some("83"), petis, 2000, SettlementKind::ShortCarryFwd, None),
        );
    }
    for x in [
        "0",
        "-1",
        "+1",
        "02",
        "1.5",
        "1,000",
        "4294967296",
        "",
        "x",
        "٢",
    ] {
        assert_invalid(&at(x));
    }
}

#[test]
fn extra_short_settlement_combined_rejects_everything_else() {
    for text in [
        // Wrong pairings.
        "inv 83 | 2 peti combined | net EXTRA 0.2 kg | carry fwd",
        "inv 83 | 2 peti combined | net EXTRA 0.2 kg | price diff @1",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | billed @1",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | carry fwd @1",
        "inv 83 | 2 peti combined | net EXTRA 0.2 kg | billed",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | price diff",
        "inv 83 | 2 peti combined | net EXTRA 0.2 kg | billed @1 @1",
        "inv 83 | 2 peti combined | net EXTRA 0.2 kg | billed 1",
        "inv 83 | 2 peti combined | net EXTRA 0.2 kg | billed @0",
        "inv 83 | 2 peti combined | net EXTRA 0.2 kg | Extra billed @1",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | Short carry fwd",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | Short price diff @1",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | carry",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | carry forward",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | carryfwd",
        "inv 83 | 2 peti combined | net NONE 0.2 kg | carry fwd",
        "inv 83 | 2 peti combined | net 0.2 kg | carry fwd",
        "inv 83 | 2 peti combined | net EXTRA SHORT 0.2 kg | carry fwd",
        // Missing, extra, empty and edge segments.
        "inv 83 | 2 peti combined | net SHORT 0.2 kg",
        "2 peti combined | net SHORT 0.2 kg | carry fwd",
        "inv 83 | net SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 peti combined | carry fwd",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | carry fwd | x",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | carry fwd |",
        "| inv 83 | 2 peti combined | net SHORT 0.2 kg | carry fwd",
        "inv 83 || 2 peti combined | net SHORT 0.2 kg | carry fwd",
        "inv 83 | | 2 peti combined | net SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | \t ",
        "|||",
        "| | | ",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg || carry fwd",
        // Misspelt or missing words.
        "inv 83 | 2 petis combined | net SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 pti combined | net SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 combined | net SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 peti combine | net SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 peti | net SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 peti combined now | net SHORT 0.2 kg | carry fwd",
        "inv 83 | peti combined | net SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 peti combined | nett SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 peti combined | SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 peti combined | net SHORT 0.2 kgs | carry fwd",
        "inv 83 | 2 peti combined | net SHORT 0.2 | carry fwd",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg kg | carry fwd",
        "inv 83 | 2 peti combined | net SHORT kg | carry fwd",
        // Invoice segment.
        "inv | 2 peti combined | net SHORT 0.2 kg | carry fwd",
        "83 | 2 peti combined | net SHORT 0.2 kg | carry fwd",
        "inv 8 3 | 2 peti combined | net SHORT 0.2 kg | carry fwd",
        "invoice 83 | 2 peti combined | net SHORT 0.2 kg | carry fwd",
        "inv 8#3 | 2 peti combined | net SHORT 0.2 kg | carry fwd",
        "inv - - | 2 peti combined | net SHORT 0.2 kg | carry fwd",
        // Segments out of order.
        "2 peti combined | inv 83 | net SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 peti combined | carry fwd | net SHORT 0.2 kg",
        // A v057 text spliced in.
        "Extra billed @1,52,000 inv 83 | 2 peti combined | net EXTRA 0.2 kg | billed @1,52,000",
        "Short carry fwd | 2 peti combined | net SHORT 0.2 kg | carry fwd",
        "Extra billed @1,52,000 inv 83 |",
        "Short carry fwd |",
        // Other separators.
        "inv 83 , 2 peti combined , net SHORT 0.2 kg , carry fwd",
        "inv 83 / 2 peti combined / net SHORT 0.2 kg / carry fwd",
        "inv 83 ¦ 2 peti combined ¦ net SHORT 0.2 kg ¦ carry fwd",
        // Non-ASCII and newlines inside.
        "inv 83 | ٢ peti combined | net SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 peti combined | net SHORT ०.२ kg | carry fwd",
        "inv 83 | 2 peti combined | net EXTRA 0.2 kg | billed @१,५२,०००",
        "inv 83 |\u{a0}2 peti combined | net SHORT 0.2 kg | carry fwd",
        "inv 83 | 2\u{a0}peti combined | net SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | carry fwd\u{a0}",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | carry\nfwd",
        "inv 83\n| 2 peti combined | net SHORT 0.2 kg | carry fwd",
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | ｃarry fwd",
    ] {
        assert_invalid(text);
    }
    let long_inv = "9".repeat(33);
    assert_invalid(&format!(
        "inv {long_inv} | 2 peti combined | net SHORT 0.2 kg | carry fwd"
    ));
}

#[test]
fn extra_short_settlement_combined_v057_still_v057() {
    for (text, want) in [
        (
            "Extra billed @1,52,000 inv 83",
            ExtraShortSettlement {
                kind: SettlementKind::ExtraBilled,
                rate: Some(Money::from_paise(15_200_000)),
                invoice_no: Some("83"),
            },
        ),
        (
            "Short price diff @1,52,000",
            ExtraShortSettlement {
                kind: SettlementKind::ShortPriceDiff,
                rate: Some(Money::from_paise(15_200_000)),
                invoice_no: None,
            },
        ),
        (
            "Short carry fwd",
            ExtraShortSettlement {
                kind: SettlementKind::ShortCarryFwd,
                rate: None,
                invoice_no: None,
            },
        ),
        // The v057 quirk stays: `inv -` is the invoice number `-`.
        (
            "Extra billed @1 inv -",
            ExtraShortSettlement {
                kind: SettlementKind::ExtraBilled,
                rate: Some(Money::from_paise(100)),
                invoice_no: Some("-"),
            },
        ),
    ] {
        assert_eq!(parsed(text), Ok(want), "case {text:?}");
        assert_eq!(
            text_parsed(text),
            Ok(SettlementText::V057(want)),
            "case {text:?}"
        );
        assert_eq!(text_parsed(text).map(SettlementText::settlement), Ok(want));
    }
}

/// The longest valid combined text: a 32-char invoice, a `u32::MAX` peti count, the widest
/// maximum kg, the longest rate and the longer `price diff` tail, single spaces throughout.
fn longest() -> String {
    format!(
        "inv {} | {} peti combined | net SHORT 100000.0000 kg | price diff @92,23,37,20,36,85,47,758.07",
        "A".repeat(32),
        u32::MAX
    )
}

#[test]
fn extra_short_settlement_combined_longest_fits_cap() {
    let text = longest();
    assert_eq!(text.len(), 132);
    assert!(text.len() <= MAX_TEXT_BYTES);
    assert_combined(
        &text,
        CombinedSettlement {
            invoice_no: Some(&"A".repeat(32)),
            petis: u32::MAX,
            kg_e4: 1_000_000_000,
            kind: SettlementKind::ShortPriceDiff,
            rate: Some(Money::from_paise(i64::MAX)),
        },
    );
    let at_cap = format!("{text}{}", " ".repeat(MAX_TEXT_BYTES - text.len()));
    assert_eq!(at_cap.len(), MAX_TEXT_BYTES);
    assert!(text_parsed(&at_cap).is_ok());
    let over_cap = format!("{at_cap} ");
    assert_eq!(over_cap.len(), MAX_TEXT_BYTES + 1);
    assert_invalid(&over_cap);
}

fn combined_text() -> impl Strategy<Value = String> {
    prop_oneof![
        "(?s).{0,300}",
        concat!(
            "[ \\t]{0,2}(inv|INV|Inv|in)[ \\t]{0,2} (83|-|INV/1|8 3|)[ \\t]{0,2}\\|",
            "[ \\t]{0,2}(2|0|02|4294967295|4294967296|1.5|-1)[ \\t]{0,2} (peti|PETI|petis)",
            "[ \\t]{0,2} (combined|COMBINED|combine)[ \\t]{0,2}\\|",
            "[ \\t]{0,2}(net|NET|nett)[ \\t]{0,2} (EXTRA|SHORT|extra|short|NONE)",
            "[ \\t]{0,2} (0.2|1|0|100000|100000.0001|.5|0.12345)[ \\t]{0,2} (kg|KG|kgs)?",
            "[ \\t]{0,2}\\|[ \\t]{0,2}",
            "(billed @1,53,000|price diff @1,53,000|carry fwd|carry fwd @1|billed|Extra billed @1)",
            "[ \\t]{0,2}(\\|)?",
        ),
        "(inv [0-9-]{1,3} ?\\|){0,2}[ a-z0-9.@,|]{0,40}",
    ]
}

proptest! {
    #[test]
    fn extra_short_settlement_combined_proptest_no_panic(text in combined_text()) {
        let new = text_parsed(&text);
        let old = parsed(&text);
        match new {
            Ok(t) => {
                prop_assert!(text.len() <= MAX_TEXT_BYTES && text.is_ascii());
                let s = t.settlement();
                prop_assert_eq!(s.rate.is_some(), s.kind != SettlementKind::ShortCarryFwd);
                if let SettlementText::Combined(c) = t {
                    prop_assert_eq!(c.rate.is_some(), c.kind != SettlementKind::ShortCarryFwd);
                    prop_assert!(c.petis > 0);
                    prop_assert!(c.kg_e4 > 0 && c.kg_e4 <= 1_000_000_000);
                }
                prop_assert_eq!(old, Ok(s));
            }
            Err(err) => {
                prop_assert_eq!(err, ExtraShortSettlementErr::Invalid);
                prop_assert_eq!(old, INVALID);
            }
        }
    }
}
