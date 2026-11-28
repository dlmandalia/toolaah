//! U1.55 M23 number_kind tests (binary `number_kind`). Every test name contains `number_kind`, so
//! `cargo nextest run -p toolaah-wa-parse -E 'test(/number_kind/)'` selects all of them.

use proptest::prelude::*;
use toolaah_ports::{MockWaParse, ParseCtx, ParseErr, WaParse};
use toolaah_types::Money;
use toolaah_wa_parse::number_kind::{self, ambiguous_number};

const AMBIGUOUS: ParseErr = ParseErr::Ambiguous("mcx", "net");

/// Req 8: every one of these is `Unknown` / `None`.
const UNKNOWN_SAMPLES: &[&str] = &[
    "",
    "   \n\t ",
    "1 peti 167769 -400 Shyam bullion c g road",
    "7 peti price 169536 Chintamani",
    "Mcx price 159320",
    "2 peti with GST price 180300 Parekh brothers Rajkot",
    "4 peti moon star -50 and Mcx price is 151982",
    "2 peti -1100 Chintamani next week",
    "1 peti Jain Jwels -300",
    "4 peti stop buy limit 171100",
    "Total 10",
    "10 more",
    "another 10",
    "good morning",
    "Ok",
    "-150169",
    "+150169",
    "150169.50",
    "1,50,169",
    "92233720368547759",
    "0 peti 150169",
    "1 peti 150169 150170",
    "1 peti",
];

/// AT-FR-108-a table: message, expected paise.
const AMBIGUOUS_SAMPLES: &[(&str, i64)] = &[
    ("150169", 15_016_900),
    ("149450", 14_945_000),
    ("  150169\n", 15_016_900),
    ("PURCHASE JJPL 1 PETI 150169", 15_016_900),
    ("purchase jjpl 1 peti 150169", 15_016_900),
    ("PURCHASE ... JJPL 1 PETI 150169", 15_016_900),
    ("PURCHASE\nJJPL\n1 PETI\n150169", 15_016_900),
];

fn ctx() -> ParseCtx {
    let mut ctx = ParseCtx::default();
    ctx.chat_jid = "120363000000000000@g.us".to_owned();
    ctx.sender = "919800000000@s.whatsapp.net".to_owned();
    ctx.reply_to_msg_id = Some("ABCD".to_owned());
    ctx.edited = true;
    ctx
}

/// 4097 bytes that would be a bare number if the size cap did not come first.
fn long_text() -> String {
    format!("150169{}", " ".repeat(4091))
}

#[test]
fn number_kind_at_fr_108_a() {
    let c = ctx();
    for (text, paise) in AMBIGUOUS_SAMPLES {
        assert_eq!(number_kind::parse(text, &c), Err(AMBIGUOUS), "{text:?}");
        assert_eq!(
            ambiguous_number(text),
            Some(Money::from_paise(*paise)),
            "{text:?}"
        );
    }
    for text in UNKNOWN_SAMPLES {
        assert_eq!(
            number_kind::parse(text, &c),
            Err(ParseErr::Unknown),
            "{text:?}"
        );
        assert_eq!(ambiguous_number(text), None, "{text:?}");
    }
    let long = long_text();
    assert_eq!(number_kind::parse(&long, &c), Err(ParseErr::Unknown));
    assert_eq!(ambiguous_number(&long), None);
}

#[test]
fn number_kind_implements_port_against_mock() {
    let mut mock = MockWaParse::new();
    mock.expect_parse().returning(number_kind::parse);
    let port: &dyn WaParse = &mock;
    let c = ctx();
    let samples = AMBIGUOUS_SAMPLES
        .iter()
        .map(|(t, _)| *t)
        .chain(UNKNOWN_SAMPLES.iter().copied());
    for text in samples {
        assert_eq!(
            port.parse(text, &c),
            number_kind::parse(text, &c),
            "{text:?}"
        );
    }
}

#[test]
fn number_kind_errors_typed_zero_writes() {
    let cases: Vec<(String, Result<(), ParseErr>)> = vec![
        (long_text(), Err(ParseErr::Unknown)),
        ("1".repeat(25), Err(ParseErr::Unknown)),
        ("0 peti 150169".to_owned(), Err(ParseErr::Unknown)),
        ("1 peti 150169 150170".to_owned(), Err(ParseErr::Unknown)),
        (
            "4 peti stop buy limit 171100".to_owned(),
            Err(ParseErr::Unknown),
        ),
        ("150169".to_owned(), Err(AMBIGUOUS)),
        ("PURCHASE JJPL 1 PETI 150169".to_owned(), Err(AMBIGUOUS)),
    ];
    let c = ctx();
    for (text, want) in cases {
        let text_before = text.clone();
        let ctx_before = c.clone();
        let got = number_kind::parse(&text, &c).map(|_| ());
        assert_eq!(got, want, "{text:?}");
        assert_eq!(text, text_before);
        assert_eq!(c, ctx_before);
    }
}

fn word() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("MCX".to_owned()),
        Just("Net".to_owned()),
        Just("PrIcE".to_owned()),
        Just("rate".to_owned()),
        Just("Premium".to_owned()),
        Just("PETI".to_owned()),
        Just("peti".to_owned()),
        Just("LiMiT".to_owned()),
        Just("Total".to_owned()),
        Just("MORE".to_owned()),
        Just("another".to_owned()),
        "[0-9]{1,25}",
        "[+-][0-9]{1,6}",
        "[0-9]{1,3},[0-9]{2,3}",
        "[0-9]{1,6}\\.[0-9]{1,2}",
        "\\PC{1,8}",
        "[\\x00-\\x1f]{1,3}",
    ]
}

fn sep() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(" ".to_owned()),
        Just("\n".to_owned()),
        Just("\t".to_owned()),
        Just("\u{a0}".to_owned()),
        Just("\u{3000}".to_owned()),
        Just("  \r\n ".to_owned()),
    ]
}

fn message() -> impl Strategy<Value = String> {
    prop_oneof![
        any::<String>(),
        prop::collection::vec((word(), sep()), 0..12)
            .prop_map(|parts| parts.into_iter().map(|(w, s)| w + &s).collect::<String>()),
        ("[0-9 ]{0,40}", 4000usize..4200).prop_map(|(s, n)| "1 peti ".repeat(n / 7) + &s),
    ]
}

fn any_ctx() -> impl Strategy<Value = ParseCtx> {
    (
        any::<String>(),
        any::<String>(),
        any::<Option<String>>(),
        any::<bool>(),
    )
        .prop_map(|(chat_jid, sender, reply_to_msg_id, edited)| {
            let mut c = ParseCtx::default();
            c.chat_jid = chat_jid;
            c.sender = sender;
            c.reply_to_msg_id = reply_to_msg_id;
            c.edited = edited;
            c
        })
}

proptest! {
    #[test]
    fn number_kind_proptest_no_panic(text in message(), c in any_ctx()) {
        let got = number_kind::parse(&text, &c);
        prop_assert!(got.is_err());
        let amb = got == Err(AMBIGUOUS);
        prop_assert!(amb || got == Err(ParseErr::Unknown));
        prop_assert_eq!(amb, ambiguous_number(&text).is_some());
    }
}

#[test]
fn number_kind_hot_path_100pct_lines() {
    // Branches the table above does not reach: case-1 overflow, count over u32, leading zeros,
    // a digit-bearing word next to a peti count, the count picked from later in the text, and odd
    // Unicode whitespace.
    let c = ctx();
    let cases: &[(&str, Option<i64>)] = &[
        ("92233720368547758", Some(9_223_372_036_854_775_800)),
        ("0", Some(0)),
        ("4294967296 peti 150169", None),
        ("01 peti 150169", Some(15_016_900)),
        ("1 peti 150169 JJPL2", None),
        ("JJPL 150169 2 peti", Some(15_016_900)),
        ("1 peti 92233720368547759", None),
        ("1\u{3000}peti\u{a0}150169", Some(15_016_900)),
        ("1 peti 150169 rate", None),
        ("1 peti 150169 premium", None),
        ("1 peti 150169 mcx", None),
        ("1 peti 150169 total", None),
        ("1 peti 150169 more", None),
        ("1 peti 150169 another", None),
        ("1 peti net 150169", Some(15_016_900)),
    ];
    for (text, paise) in cases {
        let want = paise.map(Money::from_paise);
        assert_eq!(ambiguous_number(text), want, "{text:?}");
        let parsed = number_kind::parse(text, &c);
        match want {
            Some(_) => assert_eq!(parsed, Err(AMBIGUOUS), "{text:?}"),
            None => assert_eq!(parsed, Err(ParseErr::Unknown), "{text:?}"),
        }
    }
}
