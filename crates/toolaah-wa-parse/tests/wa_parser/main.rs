//! CR-134 (M23): `WaParser`, the one `impl WaParse` (FR-60, FR-61, FR-108, FR-109).
//! Every test name contains `wa_parser`, so `-E 'test(/wa_parser/)'` selects them all.

use std::sync::Arc;

use proptest::prelude::*;
use toolaah_ports::{Intent, ParseCtx, ParseErr, Side, WaParse};
use toolaah_wa_parse::groups::GroupConfig;
use toolaah_wa_parse::wa_parser::WaParser;
use toolaah_wa_parse::{booking, more, qty_cut, total};

const BULLION_JID: &str = "120363000000000001@g.us";
const DELIVERY_JID: &str = "120363000000000002@g.us";
const OTHER_JID: &str = "120363000000000003@g.us";
const SENDER: &str = "919800000000@s.whatsapp.net";

const AMBIGUOUS: Result<Intent, ParseErr> = Err(ParseErr::Ambiguous("mcx", "net"));

fn parser() -> WaParser {
    WaParser::new(GroupConfig::new(BULLION_JID, DELIVERY_JID))
}

fn ctx(chat_jid: &str) -> ParseCtx {
    let mut ctx = ParseCtx::default();
    ctx.chat_jid = chat_jid.to_owned();
    ctx.sender = SENDER.to_owned();
    ctx
}

/// Calls `WaParser::parse` and checks neither input changed (zero writes).
fn parsed(text: &str, chat_jid: &str) -> Result<Intent, ParseErr> {
    let ctx = ctx(chat_jid);
    let (text_before, ctx_before) = (text.to_owned(), ctx.clone());
    let out = parser().parse(text, &ctx);
    assert_eq!(text, text_before, "parse changed its text");
    assert_eq!(ctx, ctx_before, "parse changed its ctx");
    out
}

/// The intent's `kind`, or the error.
fn kind(out: &Result<Intent, ParseErr>) -> Result<Option<&str>, ParseErr> {
    out.as_ref().map(|i| i.kind.as_deref()).map_err(|e| *e)
}

#[test]
fn wa_parser_one_message_per_reader_in_bullion() {
    let c = ctx(BULLION_JID);
    for text in [
        "1 peti -400 Usha Jwels",
        "mcx price 151982",
        "cancel Usha Jwels 2 peti",
    ] {
        let got = parsed(text, BULLION_JID);
        assert!(got.is_ok(), "{text:?} gave {got:?}");
        assert_eq!(got, booking::parse(text, &c), "{text:?}");
    }
    assert_eq!(
        kind(&parsed("1 peti -400 Usha Jwels", BULLION_JID)),
        Ok(Some("trade"))
    );
    assert_eq!(
        kind(&parsed("mcx price 151982", BULLION_JID)),
        Ok(Some("fix"))
    );
    assert_eq!(
        kind(&parsed("cancel Usha Jwels 2 peti", BULLION_JID)),
        Ok(Some("cancel"))
    );

    let total = parsed("Total 10", BULLION_JID);
    assert_eq!(total, total::parse_total("Total 10", &c));
    let intent = total.unwrap_or_default();
    assert_eq!(intent.kind.as_deref(), Some("top_up"));
    assert_eq!(intent.total_mode.as_deref(), Some("total"));
    assert_eq!(intent.peti, Some(10));

    for (text, peti) in [("10 more", 10), ("another 5 peti", 5)] {
        let got = parsed(text, BULLION_JID);
        assert_eq!(got, more::parse_more(text, &c), "{text:?}");
        let intent = got.unwrap_or_default();
        assert_eq!(intent.kind.as_deref(), Some("top_up"), "{text:?}");
        assert_eq!(intent.total_mode.as_deref(), Some("more"), "{text:?}");
        assert_eq!(intent.peti, Some(peti), "{text:?}");
    }

    let cut = "cut 2 peti mcx 152739";
    let got = parsed(cut, BULLION_JID);
    assert!(got.is_ok(), "{got:?}");
    assert_eq!(got.ok(), qty_cut::parse_qty_cut(cut, &c));

    assert_eq!(parsed("150169", BULLION_JID), AMBIGUOUS);
}

#[test]
fn wa_parser_routes_buy_and_outright_trades_in_bullion() {
    for (text, side, gst) in [
        (
            "5 peti buy -600 from JJPL WEDNESDAY delivery",
            Side::Buy,
            false,
        ),
        (
            "2 peti with GST price 180300 Parekh brothers Rajkot",
            Side::Sell,
            true,
        ),
        (
            "4 peti moon star -50 and Mcx price is 151982",
            Side::Sell,
            false,
        ),
    ] {
        let got = parsed(text, BULLION_JID);
        assert_eq!(got, booking::parse(text, &ctx(BULLION_JID)), "{text:?}");
        let intent = got.unwrap_or_default();
        assert_eq!(intent.kind.as_deref(), Some("trade"), "{text:?}");
        assert_eq!(intent.side, Some(side), "{text:?}");
        assert_eq!(intent.gst_incl_price.is_some(), gst, "{text:?}");
        assert_eq!(
            parsed(text, DELIVERY_JID),
            Err(ParseErr::WrongGroup),
            "{text:?}"
        );
    }
}

#[test]
fn wa_parser_cr178_trailing_hint_and_price_clause() {
    for text in [
        "2 peti -1100 Chintamani next week",
        "7 peti price 169536 Chintamani",
    ] {
        let got = parsed(text, BULLION_JID);
        assert_eq!(got, booking::parse(text, &ctx(BULLION_JID)), "{text:?}");
        let intent = got.unwrap_or_default();
        assert_eq!(intent.kind.as_deref(), Some("trade"), "{text:?}");
        assert_eq!(intent.party_raw.as_deref(), Some("Chintamani"), "{text:?}");
    }
}

#[test]
fn wa_parser_number_kind_before_booking() {
    assert_eq!(
        parsed("PURCHASE JJPL 1 PETI 150169", BULLION_JID),
        AMBIGUOUS
    );
    // The booking reader alone would take it as a trade with no price.
    assert_eq!(
        kind(&booking::parse(
            "PURCHASE JJPL 1 PETI 150169",
            &ctx(BULLION_JID)
        )),
        Ok(Some("trade"))
    );
}

#[test]
fn wa_parser_total_more_qty_cut_before_booking() {
    let c = ctx(BULLION_JID);
    for (text, want) in [
        ("Total 10 peti", "top_up"),
        ("10 peti more", "top_up"),
        ("cut 2 peti mcx 152739", "qty_cut"),
    ] {
        assert_eq!(kind(&parsed(text, BULLION_JID)), Ok(Some(want)), "{text:?}");
        // The booking reader alone would take each as a trade.
        assert_eq!(
            kind(&booking::parse(text, &c)),
            Ok(Some("trade")),
            "{text:?}"
        );
    }
    assert_eq!(
        parsed("Total 10 peti", BULLION_JID)
            .unwrap_or_default()
            .total_mode
            .as_deref(),
        Some("total")
    );
    assert_eq!(
        parsed("10 peti more", BULLION_JID)
            .unwrap_or_default()
            .total_mode
            .as_deref(),
        Some("more")
    );
}

#[test]
fn wa_parser_wrong_group_each_direction() {
    // Bullion-home kinds in Delivery.
    assert_eq!(
        parsed("1 peti -400 Usha Jwels", DELIVERY_JID),
        Err(ParseErr::WrongGroup)
    );
    assert_eq!(parsed("150169", DELIVERY_JID), Err(ParseErr::WrongGroup));
    for text in ["Total 10", "10 more", "mcx price 151982"] {
        assert_eq!(
            parsed(text, DELIVERY_JID),
            Err(ParseErr::WrongGroup),
            "{text:?}"
        );
    }
    // Any-home cancel and the unrouted qty cut are taken in Delivery.
    let d = ctx(DELIVERY_JID);
    let cancel = parsed("cancel Usha Jwels 2 peti", DELIVERY_JID);
    assert_eq!(kind(&cancel), Ok(Some("cancel")));
    assert_eq!(cancel, booking::parse("cancel Usha Jwels 2 peti", &d));
    let cut = parsed("cut 2 peti mcx 152739", DELIVERY_JID);
    assert_eq!(kind(&cut), Ok(Some("qty_cut")));
    assert_eq!(
        cut.ok(),
        qty_cut::parse_qty_cut("cut 2 peti mcx 152739", &d)
    );
    // Every Bullion-home message is taken in Bullion.
    for text in [
        "1 peti -400 Usha Jwels",
        "mcx price 151982",
        "cancel Usha Jwels 2 peti",
        "Total 10",
        "10 more",
        "another 5 peti",
        "cut 2 peti mcx 152739",
    ] {
        assert!(parsed(text, BULLION_JID).is_ok(), "{text:?}");
    }
    assert_eq!(parsed("150169", BULLION_JID), AMBIGUOUS);
}

#[test]
fn wa_parser_unpriced_trade_in_delivery_is_unknown() {
    let text = "Usha Jwels 2 peti today delivery";
    assert_eq!(parsed(text, DELIVERY_JID), Err(ParseErr::Unknown));
    let got = parsed(text, BULLION_JID);
    assert_eq!(kind(&got), Ok(Some("trade")));
    assert_eq!(got, booking::parse(text, &ctx(BULLION_JID)));
}

#[test]
fn wa_parser_unknown_or_empty_chat_is_unknown() {
    for jid in [OTHER_JID, ""] {
        for text in ["1 peti -400 Usha Jwels", "150169"] {
            assert_eq!(
                parsed(text, jid),
                Err(ParseErr::Unknown),
                "{jid:?} {text:?}"
            );
        }
    }
}

#[test]
fn wa_parser_over_4096_bytes_is_unknown() {
    let mut long = "1 peti ".repeat(600);
    assert!(long.len() > 4096);
    assert_eq!(parsed(&long, BULLION_JID), Err(ParseErr::Unknown));

    long.truncate(4096);
    long.push('1');
    assert_eq!(long.len(), 4097);
    assert_eq!(parsed(&long, BULLION_JID), Err(ParseErr::Unknown));
    // `Total 10` padded to 4096 bytes parses; one byte more does not.
    let mut padded = format!("Total 10{}", " ".repeat(4088));
    assert_eq!(padded.len(), 4096);
    assert_eq!(kind(&parsed(&padded, BULLION_JID)), Ok(Some("top_up")));
    padded.push(' ');
    assert_eq!(padded.len(), 4097);
    assert_eq!(parsed(&padded, BULLION_JID), Err(ParseErr::Unknown));
    assert!(total::parse_total(&padded, &ctx(BULLION_JID)).is_ok());
    assert_eq!(
        parsed(&"x".repeat(4097), BULLION_JID),
        Err(ParseErr::Unknown)
    );
}

#[test]
fn wa_parser_no_reader_is_unknown() {
    for jid in [BULLION_JID, DELIVERY_JID] {
        assert_eq!(
            parsed("good morning", jid),
            Err(ParseErr::Unknown),
            "{jid:?}"
        );
        assert_eq!(parsed("", jid), Err(ParseErr::Unknown), "{jid:?}");
    }
}

#[test]
fn wa_parser_is_an_arc_dyn_wa_parse() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<WaParser>();
    let port: Arc<dyn WaParse> = Arc::new(parser());
    assert_eq!(port.parse("150169", &ctx(BULLION_JID)), AMBIGUOUS);
    let clone = Arc::clone(&port);
    assert_eq!(
        clone.parse("good morning", &ctx(BULLION_JID)),
        Err(ParseErr::Unknown)
    );
}

fn any_ctx() -> impl Strategy<Value = ParseCtx> {
    (
        prop_oneof![
            Just(BULLION_JID.to_owned()),
            Just(DELIVERY_JID.to_owned()),
            Just(String::new()),
            any::<String>(),
        ],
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
        "(([0-9+-]{1,6}|peti|PETI|mcx|price|is|with|GST|buy|purchase|cancel|cut|total|more|another|today|delivery|kg|,|-|ü|₹)( |\t|\n)){0,40}",
        "[a-z ]{4000,4200}",
    ]
}

proptest! {
    #[test]
    fn wa_parser_proptest_no_panic(text in any_text(), c in any_ctx()) {
        let (text_before, ctx_before) = (text.clone(), c.clone());
        let first = parser().parse(&text, &c);
        prop_assert_eq!(&text, &text_before);
        prop_assert_eq!(&c, &ctx_before);
        prop_assert_eq!(parser().parse(&text, &c), first);
    }
}
