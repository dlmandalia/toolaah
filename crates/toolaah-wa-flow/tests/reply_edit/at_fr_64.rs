//! AT-FR-64-a: an edit of, or reply to, an old message edits that trade as vN+1; unclear means ask.

use toolaah_ports::{
    Intent, MockNotify, MockTradeService, Side, Source, TradePatch, UnitQty, WaInbound, WriteCtx,
};
use toolaah_types::{Money, Qty, TradeId, Version};

use crate::{
    FakeFiles, FakeTrades, MSG, OLD, P2, SENDER, aliases, ask_question, edited_msg, intent,
    no_trade_writes, reply_msg, reply_text, run, trade,
};

/// Trade service expecting exactly one `edit` of trade 1 at v3 with `patch`, returning v4.
fn one_edit(patch: TradePatch) -> MockTradeService {
    let mut s = MockTradeService::new();
    s.expect_edit()
        .times(1)
        .withf(move |ctx: &WriteCtx, id, expected, p| {
            ctx.source == Source::Wa
                && ctx.actor == SENDER
                && ctx.msg_id.as_deref() == Some(MSG)
                && *id == TradeId::new(1)
                && *expected == Version::new(3)
                && *p == patch
        })
        .returning(|_, _, _, _| Ok(trade(1, "T-0001", 4)));
    s
}

fn premium_intent() -> Intent {
    let mut i = intent(None, None);
    i.premium = Some(Money::from_paise(60_000));
    i
}

fn premium_patch() -> TradePatch {
    let mut p = TradePatch::default();
    p.premium_paise = Some(Money::from_paise(60_000));
    p
}

async fn ask_without_edit(m: &WaInbound, i: &Intent, lookup: &FakeTrades) {
    let out = run(
        m,
        i,
        &no_trade_writes(),
        &aliases(),
        &MockNotify::new(),
        lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    ask_question(&out);
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_edited_message_edits_v3_to_v4() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let out = run(
        &edited_msg(),
        &premium_intent(),
        &one_edit(premium_patch()),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    let text = reply_text(&out);
    assert!(text.contains("T-0001") && text.contains('4'), "{text}");
    assert_eq!(lookup.msg_calls(), vec![MSG.to_owned()]);
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_reply_to_old_message_edits_v3_to_v4() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let out = run(
        &reply_msg(),
        &premium_intent(),
        &one_edit(premium_patch()),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    let text = reply_text(&out);
    assert!(text.contains("T-0001") && text.contains('4'), "{text}");
    assert_eq!(lookup.msg_calls(), vec![OLD.to_owned()]);
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_patch_has_only_changed_fields() {
    // Side and qty match the trade, premium is the same; only the party and GST price change.
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let mut i = intent(None, Some("BETA"));
    i.side = Some(Side::Buy);
    i.qty = Some(Qty::from_e4(10_000));
    i.unit = Some("kg".to_owned());
    i.premium = Some(Money::from_paise(50_000));
    i.gst_incl_price = Some(Money::from_paise(9_000_000));
    let mut patch = TradePatch::default();
    patch.counterparty_id = Some(P2);
    patch.gst_incl_price_paise = Some(Money::from_paise(9_000_000));
    let out = run(
        &reply_msg(),
        &i,
        &one_edit(patch),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    assert!(reply_text(&out).contains("T-0001"));
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_side_and_qty_change() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let mut i = intent(None, None);
    i.side = Some(Side::Sell);
    i.qty = Some(Qty::from_e4(20_000));
    i.unit = Some("kg".to_owned());
    let mut patch = TradePatch::default();
    patch.side = Some(Side::Sell);
    patch.qty = Some(UnitQty::new(Qty::from_e4(20_000), "kg"));
    let out = run(
        &edited_msg(),
        &i,
        &one_edit(patch),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    assert!(reply_text(&out).contains("T-0001"));
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_unclear_no_trade_asks() {
    ask_without_edit(
        &reply_msg(),
        &premium_intent(),
        &FakeTrades::with(Vec::new()),
    )
    .await;
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_unclear_two_trades_asks_naming_both() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3), trade(2, "T-0002", 1)]);
    let out = run(
        &reply_msg(),
        &premium_intent(),
        &no_trade_writes(),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    let q = ask_question(&out);
    assert!(q.contains("T-0001") && q.contains("T-0002"), "{q}");
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_unclear_unsure_fields_asks() {
    let mut i = premium_intent();
    i.unsure_fields = vec!["premium".to_owned()];
    ask_without_edit(
        &reply_msg(),
        &i,
        &FakeTrades::with(vec![trade(1, "T-0001", 3)]),
    )
    .await;
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_unclear_nothing_changes_asks() {
    let mut i = intent(None, None);
    i.premium = Some(Money::from_paise(50_000));
    i.side = Some(Side::Buy);
    ask_without_edit(
        &reply_msg(),
        &i,
        &FakeTrades::with(vec![trade(1, "T-0001", 3)]),
    )
    .await;
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_unclear_empty_intent_asks() {
    ask_without_edit(
        &edited_msg(),
        &intent(None, None),
        &FakeTrades::with(vec![trade(1, "T-0001", 3)]),
    )
    .await;
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_unclear_unknown_party_asks() {
    let mut i = premium_intent();
    i.party_match = Some("NOBODY".to_owned());
    ask_without_edit(
        &reply_msg(),
        &i,
        &FakeTrades::with(vec![trade(1, "T-0001", 3)]),
    )
    .await;
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_unclear_ambiguous_party_asks() {
    let mut i = premium_intent();
    i.party_match = Some("TWIN".to_owned());
    ask_without_edit(
        &reply_msg(),
        &i,
        &FakeTrades::with(vec![trade(1, "T-0001", 3)]),
    )
    .await;
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_unclear_qty_without_unit_asks() {
    let mut i = intent(None, None);
    i.qty = Some(Qty::from_e4(20_000));
    ask_without_edit(
        &reply_msg(),
        &i,
        &FakeTrades::with(vec![trade(1, "T-0001", 3)]),
    )
    .await;
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_unclear_qty_unit_mismatch_asks() {
    let mut i = intent(None, None);
    i.qty = Some(Qty::from_e4(20_000));
    i.unit = Some("g".to_owned());
    ask_without_edit(
        &reply_msg(),
        &i,
        &FakeTrades::with(vec![trade(1, "T-0001", 3)]),
    )
    .await;
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_unclear_commodity_change_asks() {
    let mut i = premium_intent();
    i.commodity = Some("silver".to_owned());
    ask_without_edit(
        &reply_msg(),
        &i,
        &FakeTrades::with(vec![trade(1, "T-0001", 3)]),
    )
    .await;
}

#[tokio::test]
async fn reply_edit_at_fr_64_a_unclear_mcx_with_edit_asks() {
    let mut i = premium_intent();
    i.mcx = Some(Money::from_paise(7_000_000));
    ask_without_edit(
        &reply_msg(),
        &i,
        &FakeTrades::with(vec![trade(1, "T-0001", 3)]),
    )
    .await;
}
