//! U2.34 (M23): `parse_qty_cut`, the free-text qty-cut reader (FR-126; HLD SC-16/B3).
//! Every test name contains `qty_cut` or an `at_fr_126` id.

mod robust;

use toolaah_ports::{Intent, ParseCtx};
use toolaah_types::{Money, Qty};
use toolaah_wa_parse::qty_cut::parse_qty_cut;

fn ctx(reply_to: Option<&str>) -> ParseCtx {
    let mut ctx = ParseCtx::default();
    ctx.chat_jid = "120363000000000001@g.us".to_owned();
    ctx.sender = "919800000001".to_owned();
    ctx.reply_to_msg_id = reply_to.map(str::to_owned);
    ctx
}

/// The intent a qty cut should give, everything else at its default.
fn expected(
    qty_e4: Option<i64>,
    unit: Option<&str>,
    mcx_paise: Option<i64>,
    party: Option<&str>,
    unsure: &[&str],
    reply_to: Option<&str>,
) -> Intent {
    let mut intent = Intent::default();
    intent.kind = Some("qty_cut".to_owned());
    intent.qty = qty_e4.map(Qty::from_e4);
    intent.unit = unit.map(str::to_owned);
    intent.mcx = mcx_paise.map(Money::from_paise);
    intent.party_raw = party.map(str::to_owned);
    intent.unsure_fields = unsure.iter().map(|f| (*f).to_owned()).collect();
    intent.reply_to_msg_id = reply_to.map(str::to_owned);
    intent
}

/// Calls `parse_qty_cut` and checks neither input changed afterwards.
pub(crate) fn parsed(text: &str, ctx: &ParseCtx) -> Option<Intent> {
    let (text_before, ctx_before) = (text.to_owned(), ctx.clone());
    let out = parse_qty_cut(text, ctx);
    assert_eq!(text, text_before, "parse_qty_cut changed its text");
    assert_eq!(*ctx, ctx_before, "parse_qty_cut changed its ctx");
    out
}

fn unsure(text: &str) -> Vec<String> {
    parsed(text, &ctx(None))
        .map(|i| i.unsure_fields)
        .unwrap_or_else(|| vec!["<None>".to_owned()])
}

/// AT-FR-126-a, GC-16 qty-cut 35 kg at MCX 152739. Only the parse step of the end-to-end AT is
/// covered here; settlement belongs to U2.25/U2.27/U2.29.
#[test]
fn at_fr_126_a() {
    let m1 = ctx(Some("m1"));
    assert_eq!(
        parsed("cut 35 kg sq off 152739", &m1),
        Some(expected(
            Some(350_000),
            Some("kg"),
            Some(15_273_900),
            None,
            &[],
            Some("m1")
        ))
    );
}

/// AT-FR-126-d, a partial cut of 35 kg from a 60 kg book. Only the parse step of the end-to-end
/// AT is covered here; settlement and the open remainder belong to U2.25/U2.27/U2.29.
#[test]
fn at_fr_126_d() {
    let m1 = ctx(Some("m1"));
    let intent = parsed("60 me se 35 kg cut, mcx 1,52,739", &m1);
    let intent = intent.as_ref();
    assert_eq!(intent.and_then(|i| i.kind.as_deref()), Some("qty_cut"));
    assert_eq!(intent.and_then(|i| i.qty), Some(Qty::from_e4(350_000)));
    assert_eq!(intent.and_then(|i| i.unit.as_deref()), Some("kg"));
    assert_eq!(
        intent.and_then(|i| i.mcx),
        Some(Money::from_paise(15_273_900))
    );
    assert_eq!(intent.map(|i| i.unsure_fields.len()), Some(0));
    assert_eq!(
        intent.and_then(|i| i.reply_to_msg_id.as_deref()),
        Some("m1")
    );
}

#[test]
fn qty_cut_free_text_intent_wordings() {
    let m1 = ctx(Some("m1"));
    let gc16 = |party: Option<&str>| {
        expected(
            Some(350_000),
            Some("kg"),
            Some(15_273_900),
            party,
            &[],
            Some("m1"),
        )
    };
    for text in [
        "CUT 35KG @152739",
        "reduce 35 kgs rate 152739",
        "squared off 35 kg at ₹1,52,739",
        "152739 mcx, 35 kg less",
        "Square Off 35 kilo mcx Rs 152,739",
        "35 kilos part cancel @ rs152739",
        "cancel part 35kg rate 152739.00",
        "partial cancel 35 kg sqoff 152739",
        "sq off @ 152739 35 kg",
        "cut 35 kg 152739",
        "cut 35.0000 kg mcx 152739",
        "cut 35 kg mcx 152739.",
    ] {
        assert_eq!(parsed(text, &m1), Some(gc16(None)), "case {text:?}");
    }
    assert_eq!(
        parsed("Usha Jwels 35 kg cut sq-off 152739", &m1),
        Some(gc16(Some("Usha Jwels")))
    );
    assert_eq!(
        parsed("  Usha,   Jwels!! 35 kg cut 🙏 sq-off 152739", &m1),
        Some(gc16(Some("Usha Jwels")))
    );
}

#[test]
fn qty_cut_free_text_intent_units_and_decimals() {
    let none = ctx(None);
    let cut = |text: &str| parsed(text, &none);
    assert_eq!(
        cut("cut 35.5 kg mcx 152739"),
        Some(expected(
            Some(355_000),
            Some("kg"),
            Some(15_273_900),
            None,
            &[],
            None
        ))
    );
    assert_eq!(
        cut("cut 500 gms mcx 152739.5"),
        Some(expected(
            Some(5_000_000),
            Some("g"),
            Some(15_273_950),
            None,
            &[],
            None
        ))
    );
    for text in [
        "cut 500g mcx 1",
        "cut 500 gm mcx 1",
        "cut 500 gram mcx 1",
        "cut 500 grams mcx 1",
    ] {
        assert_eq!(
            cut(text),
            Some(expected(
                Some(5_000_000),
                Some("g"),
                Some(100),
                None,
                &[],
                None
            )),
            "case {text:?}"
        );
    }
    assert_eq!(
        cut("cut 0.0001 kg mcx 15,27,390.25"),
        Some(expected(
            Some(1),
            Some("kg"),
            Some(152_739_025),
            None,
            &[],
            None
        ))
    );
    assert_eq!(
        cut("cut 35 kg mcx 1,527,390"),
        Some(expected(
            Some(350_000),
            Some("kg"),
            Some(152_739_000),
            None,
            &[],
            None
        ))
    );
    // The same qty twice is still one qty.
    assert_eq!(
        cut("cut 35 kg, yes 35 kg, mcx 152739"),
        Some(expected(
            Some(350_000),
            Some("kg"),
            Some(15_273_900),
            Some("yes"),
            &[],
            None
        ))
    );
}

#[test]
fn qty_cut_free_text_intent_unsure() {
    let none = ctx(None);
    assert_eq!(
        parsed("cut 35 kg", &none),
        Some(expected(
            Some(350_000),
            Some("kg"),
            None,
            None,
            &["mcx"],
            None
        ))
    );
    assert_eq!(
        parsed("square off at 152739", &none),
        Some(expected(None, None, Some(15_273_900), None, &["qty"], None))
    );
    for (text, want) in [
        ("cut 0 kg mcx 152739", &["qty"][..]),
        ("cut 35.12345 kg mcx 152739", &["qty"]),
        ("cut -35 kg mcx 152739", &["qty"]),
        ("cut 35 kg 40 kg mcx 152739", &["qty"]),
        ("cut 1,000 kg mcx 152739", &["qty"]),
        ("cut 2 peti mcx 152739", &["qty"]),
        ("cut 35 kg 152739 152800", &["mcx"]),
        ("cut 35 kg mcx 0", &["mcx"]),
        ("cut 35 kg mcx 152739.123", &["mcx"]),
        ("cut 35 kg mcx 15,2739", &["mcx"]),
        ("cut 35 kg mcx -152739", &["mcx"]),
        ("cut 35 kg mcx 152739 rate 152800", &["mcx"]),
        ("cut 35 152739", &["qty", "mcx"]),
        ("cut", &["qty", "mcx"]),
        ("cut 0 kg 152739", &["qty", "mcx"]),
    ] {
        assert_eq!(unsure(text), want, "case {text:?}");
    }
    // A unit-less number never becomes the qty, and stays out of the party.
    let intent = parsed("cut 35 152739", &none);
    assert_eq!(intent.as_ref().and_then(|i| i.qty), None);
    assert_eq!(intent.as_ref().and_then(|i| i.mcx), None);
    assert_eq!(intent.and_then(|i| i.party_raw), None);
}

#[test]
fn qty_cut_free_text_intent_not_a_cut() {
    let m1 = ctx(Some("m1"));
    for text in [
        "",
        "   ",
        "1 peti -400 Usha Jwels",
        "mcx price 152739",
        "Total 5",
        "2 more",
        "152739",
        "cancel Usha 2 peti",
        "cancel 35 kg mcx 152739",
        "shortcut 35 kg mcx 152739",
        "lesson 35 kg",
        "square 35 kg mcx 152739",
        "35 kg @ 152739",
    ] {
        assert_eq!(parsed(text, &m1), None, "case {text:?}");
    }
    assert_eq!(parsed(&"a".repeat(4097), &m1), None);
    let long = format!("cut 35 kg mcx 152739{}", " ".repeat(4097 - 20));
    assert_eq!(long.len(), 4097);
    assert_eq!(parsed(&long, &m1), None);
    let fits = format!("cut 35 kg mcx 152739{}", " ".repeat(4096 - 20));
    assert!(parsed(&fits, &m1).is_some());
}
