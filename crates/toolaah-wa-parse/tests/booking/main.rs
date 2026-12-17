//! U1.52 M23 booking parser tests (binary `booking`). Every test name contains `booking`, so
//! `cargo nextest run -p toolaah-wa-parse -E 'test(/booking/)'` selects all of them.

use proptest::prelude::*;
use toolaah_ports::{FixLine, Intent, MockWaParse, ParseCtx, ParseErr, Side, WaParse};
use toolaah_types::Money;
use toolaah_wa_parse::booking::parse;

fn ctx() -> ParseCtx {
    let mut c = ParseCtx::default();
    c.chat_jid = "bullion@g.us".to_owned();
    c.sender = "919800000000".to_owned();
    c
}

fn reply_ctx(id: &str) -> ParseCtx {
    let mut c = ctx();
    c.reply_to_msg_id = Some(id.to_owned());
    c
}

fn ok(text: &str) -> Intent {
    match parse(text, &ctx()) {
        Ok(i) => i,
        Err(e) => panic!("{text:?} gave {e:?}"),
    }
}

fn paise(p: i64) -> Option<Money> {
    Some(Money::from_paise(p))
}

fn line(peti: u32, mcx: i64) -> FixLine {
    let mut l = FixLine::default();
    l.peti = Some(peti);
    l.mcx = paise(mcx);
    l
}

/// Fields this unit never sets (Req 14).
fn assert_untouched(i: &Intent) {
    assert_eq!(i.party_match, None);
    assert_eq!(i.commodity, None);
    assert_eq!(i.qty, None);
    assert_eq!(i.unit, None);
    assert_eq!(i.price_type, None);
    assert_eq!(i.total_mode, None);
    assert_eq!(i.is_limit_order, None);
    assert!(i.unsure_fields.is_empty());
}

/// The sample messages and what each must parse to.
fn samples() -> Vec<(&'static str, Intent)> {
    let mut sell = Intent::default();
    sell.kind = Some("trade".to_owned());
    sell.side = Some(Side::Sell);
    sell.peti = Some(1);
    sell.premium = paise(-40_000);
    sell.party_raw = Some("Usha Jwels".to_owned());

    let mut buy = Intent::default();
    buy.kind = Some("trade".to_owned());
    buy.side = Some(Side::Buy);
    buy.peti = Some(5);
    buy.premium = paise(-60_000);
    buy.party_raw = Some("JJPL".to_owned());
    buy.delivery_hint = Some("WEDNESDAY".to_owned());

    let mut with_mcx = Intent::default();
    with_mcx.kind = Some("trade".to_owned());
    with_mcx.side = Some(Side::Sell);
    with_mcx.peti = Some(4);
    with_mcx.premium = paise(-5_000);
    with_mcx.mcx = paise(15_198_200);
    with_mcx.party_raw = Some("moon star".to_owned());

    let mut outright = Intent::default();
    outright.kind = Some("trade".to_owned());
    outright.side = Some(Side::Sell);
    outright.peti = Some(2);
    outright.gst_incl_price = paise(18_030_000);
    outright.party_raw = Some("Parekh brothers Rajkot".to_owned());

    let mut part_fix = Intent::default();
    part_fix.kind = Some("fix".to_owned());
    part_fix.fix_lines = Some(vec![line(3, 17_700_800), line(1, 17_650_000)]);

    let mut fix = Intent::default();
    fix.kind = Some("fix".to_owned());
    fix.mcx = paise(15_198_200);

    let mut cancel = Intent::default();
    cancel.kind = Some("cancel".to_owned());
    cancel.party_raw = Some("Usha Jwels".to_owned());
    cancel.peti = Some(2);

    vec![
        ("1 peti -400 Usha Jwels", sell),
        ("5 peti buy -600 from JJPL WEDNESDAY delivery", buy),
        ("4 peti moon star -50 and Mcx price is 151982", with_mcx),
        (
            "2 peti with GST price 180300 Parekh brothers Rajkot",
            outright,
        ),
        ("Mcx price 3 peti - 177008 , 1 peti - 176500", part_fix),
        ("mcx price 151982", fix),
        ("cancel Usha Jwels 2 peti", cancel),
    ]
}

/// `expected` with its case-dependent text fields changed to match an upper/lower-cased message.
fn recased(expected: &Intent, f: fn(&str) -> String) -> Intent {
    let mut e = expected.clone();
    e.party_raw = e.party_raw.as_deref().map(f);
    e.delivery_hint = e.delivery_hint.as_deref().map(f);
    e
}

#[test]
fn at_fr_61_a_booking_deal_kinds_and_chat_unknown() {
    for (text, expected) in samples() {
        let got = ok(text);
        assert_eq!(got, expected, "{text:?}");
        assert_untouched(&got);
        assert_eq!(
            ok(&text.to_uppercase()),
            recased(&expected, str::to_uppercase),
            "{text:?}"
        );
        assert_eq!(
            ok(&text.to_lowercase()),
            recased(&expected, str::to_lowercase),
            "{text:?}"
        );
    }

    // Reply id is copied onto the fix (and every Ok result).
    let fix = parse("mcx price 151982", &reply_ctx("3EB0A1")).unwrap();
    assert_eq!(fix.kind.as_deref(), Some("fix"));
    assert_eq!(fix.mcx, paise(15_198_200));
    assert_eq!(fix.reply_to_msg_id.as_deref(), Some("3EB0A1"));
    for (text, _) in samples() {
        let got = parse(text, &reply_ctx("r1")).unwrap();
        assert_eq!(got.reply_to_msg_id.as_deref(), Some("r1"), "{text:?}");
    }

    // Any whitespace run is one separator.
    assert_eq!(
        ok("1\tpeti \n -400   Usha\r\nJwels"),
        ok("1 peti -400 Usha Jwels")
    );

    for chat in ["good morning", "ok thanks", "", "GOOD MORNING", "   \t\n"] {
        assert_eq!(parse(chat, &ctx()), Err(ParseErr::Unknown), "{chat:?}");
    }
}

#[test]
fn at_fr_7_a_booking_missing_party_or_price() {
    let no_party = ok("1 peti -400");
    assert_eq!(no_party.kind.as_deref(), Some("trade"));
    assert_eq!(no_party.peti, Some(1));
    assert_eq!(no_party.premium, paise(-40_000));
    assert_eq!(no_party.party_raw, None);

    let no_price = ok("1 peti Usha Jwels");
    assert_eq!(no_price.kind.as_deref(), Some("trade"));
    assert_eq!(no_price.side, Some(Side::Sell));
    assert_eq!(no_price.party_raw.as_deref(), Some("Usha Jwels"));
    assert_eq!(no_price.premium, None);
    assert_eq!(no_price.mcx, None);
    assert_eq!(no_price.gst_incl_price, None);

    let neither = ok("3 PETI");
    assert_eq!(neither.kind.as_deref(), Some("trade"));
    assert_eq!(neither.peti, Some(3));
    assert_eq!(neither.party_raw, None);
    assert_eq!(neither.premium, None);
}

#[test]
fn booking_word_variants() {
    // Every buy word sets Buy; an unsigned premium is positive.
    for text in [
        "2 peti buy 300 JJPL",
        "2 peti purchase 300 JJPL",
        "2 peti 300 JJPL order confirmed",
    ] {
        let i = ok(text);
        assert_eq!(i.side, Some(Side::Buy), "{text:?}");
        assert_eq!(i.premium, paise(30_000), "{text:?}");
        assert_eq!(i.party_raw.as_deref(), Some("JJPL"), "{text:?}");
    }
    assert_eq!(ok("2 peti +300 JJPL").premium, paise(30_000));
    // `from` takes only the text after it as the party.
    let from = ok("2 peti -100 from Moon Star");
    assert_eq!(from.side, Some(Side::Buy));
    assert_eq!(from.party_raw.as_deref(), Some("Moon Star"));
    assert_eq!(ok("2 peti -100 from").party_raw, None);
    let before_from = ok("2 peti kindly -100 from Moon Star");
    assert_eq!(before_from.party_raw.as_deref(), Some("Moon Star"));
    assert_eq!(before_from.premium, paise(-10_000));
    // `today delivery` is a hint; a weekday with no `delivery` stays in the party.
    let today = ok("1 peti -400 Usha today delivery");
    assert_eq!(today.delivery_hint.as_deref(), Some("today"));
    assert_eq!(today.party_raw.as_deref(), Some("Usha"));
    assert_eq!(
        ok("1 peti -400 Monday Jewels").party_raw.as_deref(),
        Some("Monday Jewels")
    );
    assert_eq!(
        ok("1 peti -400 Usha Friday").party_raw.as_deref(),
        Some("Usha Friday")
    );
    // `and` inside a party name stays; at its edge it goes.
    assert_eq!(
        ok("1 peti Ram and Sons").party_raw.as_deref(),
        Some("Ram and Sons")
    );
    assert_eq!(
        ok("1 peti and Usha -400").party_raw.as_deref(),
        Some("Usha")
    );
    // The party may come before the booking.
    assert_eq!(
        ok("Usha Jwels 1 peti -400").party_raw.as_deref(),
        Some("Usha Jwels")
    );
    // Booking with mcx and no `is`.
    let m = ok("4 peti -50 mcx price 151982 moon");
    assert_eq!(m.mcx, paise(15_198_200));
    assert_eq!(m.party_raw.as_deref(), Some("moon"));
    // Cancel without a party.
    let c = ok("cancel 2 peti");
    assert_eq!(c.kind.as_deref(), Some("cancel"));
    assert_eq!(c.party_raw, None);
    assert_eq!(c.side, None);
    // Part fix with the dash joined to the price and commas joined to tokens.
    let f = ok("mcx price is 3 peti -177008, 1 peti 176500");
    assert_eq!(
        f.fix_lines,
        Some(vec![line(3, 17_700_800), line(1, 17_650_000)])
    );
    assert_eq!(f.mcx, None);
}

#[test]
fn booking_cr178_trailing_hint_and_price_clause() {
    // GC-01a: a trailing `next week` is the delivery hint, not part of the party.
    let gc01a = ok("2 peti -1100 Chintamani next week");
    assert_eq!(gc01a.kind.as_deref(), Some("trade"));
    assert_eq!(gc01a.side, Some(Side::Sell));
    assert_eq!(gc01a.peti, Some(2));
    assert_eq!(gc01a.premium, paise(-110_000));
    assert_eq!(gc01a.party_raw.as_deref(), Some("Chintamani"));
    assert_eq!(gc01a.delivery_hint.as_deref(), Some("next week"));
    assert_untouched(&gc01a);
    // The hint keeps the words as typed.
    let upper = ok("2 peti -1100 Chintamani Next WEEK");
    assert_eq!(upper.delivery_hint.as_deref(), Some("Next WEEK"));
    assert_eq!(upper.party_raw.as_deref(), Some("Chintamani"));
    // Not the last words: it stays in the party.
    let middle = ok("1 peti -400 next week Jewels");
    assert_eq!(middle.party_raw.as_deref(), Some("next week Jewels"));
    assert_eq!(middle.delivery_hint, None);

    // GC-03a: a bare `price <n>` is the MCX price.
    let gc03a = ok("7 peti price 169536 Chintamani");
    assert_eq!(gc03a.kind.as_deref(), Some("trade"));
    assert_eq!(gc03a.side, Some(Side::Sell));
    assert_eq!(gc03a.peti, Some(7));
    assert_eq!(gc03a.mcx, paise(16_953_600));
    assert_eq!(gc03a.premium, None);
    assert_eq!(gc03a.party_raw.as_deref(), Some("Chintamani"));
    assert_untouched(&gc03a);
    assert_eq!(
        ok("7 peti PRICE is 169536 Chintamani").mcx,
        paise(16_953_600)
    );
    // A bare `price` with no amount after it stays in the party.
    assert_eq!(
        ok("1 peti -400 price Usha").party_raw.as_deref(),
        Some("price Usha")
    );

    // `mcx price` and `with gst price` keep their meaning.
    let m = ok("4 peti -50 mcx price 151982 moon");
    assert_eq!(m.mcx, paise(15_198_200));
    assert_eq!(m.premium, paise(-5_000));
    assert_eq!(m.party_raw.as_deref(), Some("moon"));
    let fix = ok("mcx price 151982");
    assert_eq!(fix.kind.as_deref(), Some("fix"));
    assert_eq!(fix.mcx, paise(15_198_200));
    let gst = ok("2 peti with GST price 180300 Parekh");
    assert_eq!(gst.gst_incl_price, paise(18_030_000));
    assert_eq!(gst.mcx, None);

    for text in [
        "1 peti mcx price 151982 price 150000 X",
        "1 peti Usha Jwels today delivery next week",
    ] {
        assert_eq!(parse(text, &ctx()), Err(ParseErr::Unknown), "{text:?}");
    }
}

/// One `<n> peti - <p>` line per count, joined by commas.
fn part_fix(lines: usize) -> String {
    let parts: Vec<&str> = std::iter::repeat_n("1 peti - 100", lines).collect();
    format!("Mcx price {}", parts.join(" , "))
}

#[test]
fn booking_errors_typed_zero_writes() {
    let long = format!("1 peti -400 {}", "x".repeat(4097 - 12));
    assert_eq!(long.len(), 4097);
    let cases = [
        long,
        "2 peti limit order -300 JJPL".to_owned(),
        "stop buy limit 5 peti".to_owned(),
        "151982".to_owned(),
        "0 peti -400 X".to_owned(),
        format!("{} peti -400 X", u64::from(u32::MAX) + 1),
        format!("1 peti -{} X", i64::MAX / 100 + 1),
        format!("1 peti with gst price {} X", i64::MAX / 100 + 1),
        format!("1 peti mcx price {} X", i64::MAX),
        part_fix(17),
        // Not one of the recognised forms.
        "1 peti -400.50 Usha".to_owned(),
        "1 peti -400 -300 Usha".to_owned(),
        "1 peti mcx price".to_owned(),
        "1 peti with gst price abc".to_owned(),
        "Usha cancel 2 peti".to_owned(),
        "cancel Usha".to_owned(),
        "cancel Usha 0 peti".to_owned(),
        "mcx price".to_owned(),
        "mcx price 151982 extra".to_owned(),
        "mcx price 0 peti - 100".to_owned(),
        "mcx price 3 peti".to_owned(),
        "mcx price 3 peti - 1.5".to_owned(),
        "mcx price 3 peti - 100 200".to_owned(),
        "mcx price 3 - 100".to_owned(),
        "with gst price 180300 Parekh".to_owned(),
        "peti".to_owned(),
    ];
    for text in cases {
        let c = reply_ctx("m1");
        let (text_before, ctx_before) = (text.clone(), c.clone());
        assert_eq!(parse(&text, &c), Err(ParseErr::Unknown), "{text:?}");
        assert_eq!(text, text_before);
        assert_eq!(c, ctx_before);
    }
    // 16 fix lines is the limit, not an error.
    let sixteen = ok(&part_fix(16));
    assert_eq!(sixteen.fix_lines.map(|l| l.len()), Some(16));
    // 4096 bytes is still parsed.
    let max = format!("1 peti -400 {}", "x".repeat(4096 - 12));
    assert_eq!(ok(&max).peti, Some(1));
}

/// Test-local port impl that delegates to `booking::parse`.
struct Booking;

impl WaParse for Booking {
    fn parse(&self, text: &str, ctx: &ParseCtx) -> Result<Intent, ParseErr> {
        parse(text, ctx)
    }
}

#[test]
fn booking_implements_port_against_mock() {
    let mut mock = MockWaParse::new();
    mock.expect_parse().returning(parse);
    let ports: [&dyn WaParse; 2] = [&mock, &Booking];
    let c = reply_ctx("q9");
    for port in ports {
        for (text, _) in samples() {
            assert_eq!(port.parse(text, &c), parse(text, &c), "{text:?}");
        }
        assert_eq!(port.parse("good morning", &c), Err(ParseErr::Unknown));
    }
}

#[test]
fn booking_hot_path_100pct_lines() {
    // One call per path through src/booking/; the coverage figure is in evidence/U1.52.
    for (text, expected) in samples() {
        assert_eq!(ok(text), expected, "{text:?}");
    }
    assert_eq!(ok("1 peti -400").party_raw, None);
    let from = ok("2 peti buy 300 pls from X");
    assert_eq!(from.side, Some(Side::Buy));
    assert_eq!(from.party_raw.as_deref(), Some("X"));
    assert_eq!(ok("2 peti 300 order confirmed").side, Some(Side::Buy));
    assert_eq!(
        ok("1 peti -400 Usha today delivery")
            .delivery_hint
            .as_deref(),
        Some("today")
    );
    assert_eq!(
        ok("2 peti -1100 Chintamani next week")
            .delivery_hint
            .as_deref(),
        Some("next week")
    );
    assert_eq!(ok("7 peti price 169536 Chintamani").mcx, paise(16_953_600));
    assert_eq!(ok("1 peti price X").party_raw.as_deref(), Some("price X"));
    assert_eq!(ok(&part_fix(16)).fix_lines.map(|l| l.len()), Some(16));
    for text in [
        "",
        "   ",
        "151982",
        "2 peti limit order",
        "stop buy limit 5 peti",
        "0 peti",
        "4294967296 peti",
        "1 peti -400 -300",
        "1 peti -1.5",
        "1 peti mcx price",
        "Usha cancel 2 peti",
        "cancel Usha",
        "mcx price 3 peti",
        "mcx price 3 - 100",
        "mcx price 151982 extra",
        "1 peti mcx price 151982 price 150000 X",
        "1 peti Usha today delivery next week",
    ] {
        assert_eq!(parse(text, &ctx()), Err(ParseErr::Unknown), "{text:?}");
    }
    assert_eq!(parse(&part_fix(17), &ctx()), Err(ParseErr::Unknown));
    assert_eq!(
        parse(&"1 peti ".repeat(600), &ctx()),
        Err(ParseErr::Unknown)
    );
}

fn any_ctx() -> impl Strategy<Value = ParseCtx> {
    (
        any::<String>(),
        any::<String>(),
        proptest::option::of(any::<String>()),
        any::<bool>(),
    )
        .prop_map(|(chat_jid, sender, reply, edited)| {
            let mut c = ParseCtx::default();
            c.chat_jid = chat_jid;
            c.sender = sender;
            c.reply_to_msg_id = reply;
            c.edited = edited;
            c
        })
}

fn any_text() -> impl Strategy<Value = String> {
    prop_oneof![
        any::<String>(),
        "\\PC{0,64}",
        "[ \t\r\n\u{a0}\u{3000}]{0,16}",
        "(([0-9+-]{1,6}|peti|PETI|mcx|Mcx|price|is|with|GST|buy|from|purchase|order|confirmed|cancel|limit|stop|and|today|monday|delivery|,|-|ü|₹)( |\t|\n|  )){0,40}",
        proptest::collection::vec("[0-9+-]{1,22}|peti|mcx price|with gst price|from|cancel|,|-|today delivery|[a-zé]{1,8}", 0..40)
            .prop_map(|v| v.join(" ")),
        "[a-z ]{4000,4200}",
    ]
}

proptest! {
    #[test]
    fn booking_proptest_no_panic(text in any_text(), c in any_ctx()) {
        let before = c.clone();
        let first = parse(&text, &c);
        prop_assert_eq!(&c, &before);
        if let Ok(i) = &first {
            prop_assert_eq!(&i.reply_to_msg_id, &c.reply_to_msg_id);
        }
        prop_assert_eq!(first, parse(&text, &c));
    }
}
