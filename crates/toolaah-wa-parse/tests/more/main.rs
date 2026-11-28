//! U1.54 (M23): `parse_more`, "N more" / "another N" read as a new trade of N (FR-71).
//! Every test name contains `more`, so `-E 'test(/more/)'` selects them all.

use proptest::prelude::*;
use toolaah_ports::{Intent, MockWaParse, ParseCtx, ParseErr, WaParse};
use toolaah_wa_parse::more::parse_more;
use toolaah_wa_parse::more::table::{KIND, TOTAL_MODE};

fn ctx(reply_to: Option<&str>) -> ParseCtx {
    let mut ctx = ParseCtx::default();
    ctx.chat_jid = "bullion@g.us".to_owned();
    ctx.sender = "91000@s.whatsapp.net".to_owned();
    ctx.reply_to_msg_id = reply_to.map(str::to_owned);
    ctx
}

/// The intent a match must give: defaults plus the four fields req. 6 sets.
fn expected(peti: u32, reply_to: Option<&str>) -> Intent {
    let mut intent = Intent::default();
    intent.peti = Some(peti);
    intent.kind = Some(KIND.to_owned());
    intent.total_mode = Some(TOTAL_MODE.to_owned());
    intent.reply_to_msg_id = reply_to.map(str::to_owned);
    intent
}

/// Calls `parse_more` and checks neither input changed (zero writes).
fn parsed(text: &str, ctx: &ParseCtx) -> Result<Intent, ParseErr> {
    let text_before = text.to_owned();
    let ctx_before = ctx.clone();
    let out = parse_more(text, ctx);
    assert_eq!(text, text_before, "parse_more changed its text");
    assert_eq!(*ctx, ctx_before, "parse_more changed its ctx");
    out
}

#[test]
fn more_at_fr_71_a() {
    let m1 = ctx(Some("m1"));
    let want = expected(10, Some("m1"));
    assert_eq!(parsed("10 more", &m1), Ok(want.clone()));
    assert_eq!(parsed("another 10", &m1), Ok(want.clone()));
    for text in [
        "  10   MORE ",
        "10 Peti More",
        "Another 10",
        "\t10\nmore\r\n",
        "ANOTHER   10   PETI",
        "010 more",
    ] {
        assert_eq!(parsed(text, &m1), Ok(want.clone()), "case {text:?}");
    }
    assert_eq!(parsed("another 007 peti", &m1), Ok(expected(7, Some("m1"))));
    assert_eq!(parsed("0 more", &m1), Ok(expected(0, Some("m1"))));
    let max = format!("{} more", u32::MAX);
    assert_eq!(parsed(&max, &m1), Ok(expected(u32::MAX, Some("m1"))));
    assert_eq!(parsed("10 more", &ctx(None)), Ok(expected(10, None)));
}

#[test]
fn more_implements_port_against_mock() {
    let as_port: fn(&str, &ParseCtx) -> Result<Intent, ParseErr> = parse_more;
    let mut mock = MockWaParse::new();
    mock.expect_parse().returning(parse_more);
    let port: &dyn WaParse = &mock;
    let m1 = ctx(Some("m1"));
    let accepted = as_port("10 more", &m1);
    assert!(accepted.is_ok());
    assert_eq!(port.parse("10 more", &m1), accepted);
    let rejected = as_port("more 10", &m1);
    assert_eq!(rejected, Err(ParseErr::Unknown));
    assert_eq!(port.parse("more 10", &m1), rejected);
}

#[test]
fn more_errors_typed_zero_writes() {
    let m1 = ctx(Some("m1"));
    for text in [
        "",
        "   ",
        "\t\n",
        "10",
        "10 peti",
        "more",
        "another",
        "another more",
        "peti more",
        "another peti",
        "-5 more",
        "+5 more",
        "another +5",
        "another -5",
        "10.5 more",
        "1,000 more",
        "1 000 more",
        "١٠ more",
        "another ١٠",
        "１０ more",
        "4294967296 more",
        "another 99999999999999999999",
        "another 10 more",
        "more 10",
        "10 another",
        "10 more peti",
        "peti 10 more",
        "another peti 10",
        "10 more Usha",
        "10 more at -400",
        "10 peti peti more",
        "one more",
        "10more",
        "another10",
        "10 mores",
        "anothers 10",
        "10 more more",
    ] {
        assert_eq!(parsed(text, &m1), Err(ParseErr::Unknown), "case {text:?}");
    }
}

#[test]
fn more_hot_path_100pct_lines() {
    // One call per path through src/more/; the coverage figure is in evidence/U1.54.
    let m1 = ctx(Some("m1"));
    assert_eq!(parsed("10 more", &m1), Ok(expected(10, Some("m1"))));
    assert_eq!(parsed("another 10", &m1), Ok(expected(10, Some("m1"))));
    assert_eq!(parsed("10 more Usha", &m1), Err(ParseErr::Unknown));
    assert_eq!(parsed("4294967296 more", &m1), Err(ParseErr::Unknown));
    assert_eq!(parsed("another 4294967296", &m1), Err(ParseErr::Unknown));
}

fn any_ctx() -> impl Strategy<Value = ParseCtx> {
    (
        any::<String>(),
        any::<String>(),
        proptest::option::of(any::<String>()),
        any::<bool>(),
    )
        .prop_map(|(chat_jid, sender, reply_to_msg_id, edited)| {
            let mut ctx = ParseCtx::default();
            ctx.chat_jid = chat_jid;
            ctx.sender = sender;
            ctx.reply_to_msg_id = reply_to_msg_id;
            ctx.edited = edited;
            ctx
        })
}

fn any_text() -> impl Strategy<Value = String> {
    prop_oneof![
        any::<String>(),
        "[0-9 a-zA-Z\\t\\n\\r+.,-]{0,64}",
        "(?s).{0,1024}",
    ]
    .prop_filter("at most 4096 bytes", |s| s.len() <= 4096)
}

proptest! {
    #[test]
    fn more_proptest_no_panic(text in any_text(), ctx in any_ctx()) {
        match parsed(&text, &ctx) {
            Ok(intent) => prop_assert!(intent.peti.is_some()),
            Err(err) => prop_assert_eq!(err, ParseErr::Unknown),
        }
    }

    #[test]
    fn more_proptest_any_u32(n in any::<u32>(), ctx in any_ctx()) {
        let reply_to = ctx.reply_to_msg_id.clone();
        let want = expected(n, reply_to.as_deref());
        prop_assert_eq!(parsed(&format!("{n} more"), &ctx), Ok(want.clone()));
        prop_assert_eq!(parsed(&format!("another {n}"), &ctx), Ok(want));
    }
}
