//! U1.53 (M23): `parse_total`, the "Total N" reader (FR-70; 03-hld-channels §1 top-up row).
//! Every test name contains `total`, so `-E 'test(/total/)'` selects them all.

use proptest::prelude::*;
use toolaah_ports::{Intent, MockWaParse, ParseCtx, ParseErr, WaParse};
use toolaah_wa_parse::total::parse_total;
use toolaah_wa_parse::total::table::{KIND, TOTAL_MODE};

fn ctx(reply_to: Option<&str>) -> ParseCtx {
    let mut ctx = ParseCtx::default();
    ctx.chat_jid = "120363000000000001@g.us".to_owned();
    ctx.sender = "919800000001".to_owned();
    ctx.reply_to_msg_id = reply_to.map(str::to_owned);
    ctx
}

/// The intent "Total N" should give, everything else at its default.
fn expected(peti: u32, reply_to: Option<&str>) -> Intent {
    let mut intent = Intent::default();
    intent.kind = Some(KIND.to_owned());
    intent.peti = Some(peti);
    intent.total_mode = Some(TOTAL_MODE.to_owned());
    intent.reply_to_msg_id = reply_to.map(str::to_owned);
    intent
}

/// Calls `parse_total` and checks neither input changed afterwards (zero writes).
fn parsed(text: &str, ctx: &ParseCtx) -> Result<Intent, ParseErr> {
    let (text_before, ctx_before) = (text.to_owned(), ctx.clone());
    let out = parse_total(text, ctx);
    assert_eq!(text, text_before, "parse_total changed its text");
    assert_eq!(*ctx, ctx_before, "parse_total changed its ctx");
    out
}

const REJECTED: &[&str] = &[
    "",
    "   ",
    "\t\n",
    "10",
    "peti 10",
    "Total",
    "Total peti",
    "Total -5",
    "Total +5",
    "Total 10.5",
    "Total 1,000",
    "Total \u{0661}\u{0660}",
    "Total \u{FF11}\u{FF10}",
    "Total 4294967296",
    "Total 99999999999999999999",
    "Total 10 Usha",
    "Total 10 peti peti",
    "Total 10 peti Usha",
    "Grand Total 10",
    "Total10",
    "Total 10peti",
    "Totals 10",
    "Total ten",
];

#[test]
fn total_at_fr_70_a() {
    let ctx = ctx(Some("m1"));
    assert_eq!(parsed("Total 10", &ctx), Ok(expected(10, Some("m1"))));
    for text in [
        "  total   10  ",
        "TOTAL 10 Peti",
        "Total 10 peti",
        "tOtAl\t10\npETI",
        "Total 010",
    ] {
        assert_eq!(parsed(text, &ctx), Ok(expected(10, Some("m1"))), "{text:?}");
    }
    assert_eq!(parsed("Total 007", &ctx), Ok(expected(7, Some("m1"))));
    assert_eq!(parsed("Total 0", &ctx), Ok(expected(0, Some("m1"))));
    assert_eq!(
        parsed("Total 4294967295", &ctx),
        Ok(expected(u32::MAX, Some("m1")))
    );
    let no_reply = self::ctx(None);
    assert_eq!(parsed("Total 10", &no_reply), Ok(expected(10, None)));
}

#[test]
fn total_implements_port_against_mock() {
    let as_port: fn(&str, &ParseCtx) -> Result<Intent, ParseErr> = parse_total;
    let mut mock = MockWaParse::new();
    mock.expect_parse().returning(parse_total);
    let port: &dyn WaParse = &mock;
    let ctx = ctx(Some("m1"));
    for text in ["Total 10", "Total 10 Usha"] {
        let direct = as_port(text, &ctx);
        assert_eq!(port.parse(text, &ctx), direct, "{text:?}");
    }
    assert!(as_port("Total 10", &ctx).is_ok());
    assert_eq!(as_port("Total 10 Usha", &ctx), Err(ParseErr::Unknown));
}

#[test]
fn total_errors_typed_zero_writes() {
    for reply_to in [None, Some("m1")] {
        let ctx = ctx(reply_to);
        for text in REJECTED {
            assert_eq!(parsed(text, &ctx), Err(ParseErr::Unknown), "{text:?}");
        }
    }
}

#[test]
fn total_hot_path_100pct_lines() {
    // One call per path through src/total/; the coverage figure is in evidence/U1.53.
    let ctx = ctx(Some("m1"));
    assert_eq!(parsed("Total 10", &ctx), Ok(expected(10, Some("m1"))));
    assert_eq!(parsed("Total 10 peti", &ctx), Ok(expected(10, Some("m1"))));
    assert_eq!(parsed("Total 4294967296", &ctx), Err(ParseErr::Unknown));
    assert_eq!(parsed("Total 10 Usha", &ctx), Err(ParseErr::Unknown));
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

proptest! {
    #[test]
    fn total_proptest_no_panic(
        chars in proptest::collection::vec(any::<char>(), 0..=1024),
        ctx in any_ctx(),
    ) {
        // 1024 chars of at most 4 bytes each: never more than 4096 bytes.
        let text: String = chars.into_iter().collect();
        prop_assert!(text.len() <= 4096);
        match parsed(&text, &ctx) {
            Ok(intent) => prop_assert!(intent.peti.is_some()),
            Err(err) => prop_assert_eq!(err, ParseErr::Unknown),
        }
    }

    #[test]
    fn total_proptest_any_u32(n in any::<u32>(), ctx in any_ctx()) {
        let out = parsed(&format!("Total {n}"), &ctx);
        prop_assert_eq!(out.map(|i| i.peti), Ok(Some(n)));
    }
}
