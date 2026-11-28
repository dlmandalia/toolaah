//! AT-FR-62-a: a status question gets the trade's ref, "not posted", or an ask; never a write.

use toolaah_ports::{MockNotify, MockTradeService};
use toolaah_types::Qty;
use toolaah_wa_flow::reply_edit::KIND_STATUS;

use crate::{
    FakeFiles, FakeTrades, OLD, P1, aliases, ask_question, intent, msg, reply_msg, reply_text, run,
    trade,
};

#[tokio::test]
async fn reply_edit_at_fr_62_a_one_trade_reply_names_ref() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let mut i = intent(Some(KIND_STATUS), Some("ACME"));
    i.qty = Some(Qty::from_e4(10_000));
    let out = run(
        &msg(),
        &i,
        &no_expectations(),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    assert!(reply_text(&out).contains("T-0001"));
    assert_eq!(lookup.party_calls(), vec![(P1, Some(Qty::from_e4(10_000)))]);
    assert!(lookup.msg_calls().is_empty());
}

#[tokio::test]
async fn reply_edit_at_fr_62_a_no_trade_reply_not_posted() {
    let lookup = FakeTrades::with(Vec::new());
    let out = run(
        &msg(),
        &intent(Some(KIND_STATUS), Some("ACME")),
        &no_expectations(),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    assert!(reply_text(&out).contains("not posted"));
}

#[tokio::test]
async fn reply_edit_at_fr_62_a_two_trades_ask_names_both() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3), trade(2, "T-0002", 1)]);
    let out = run(
        &msg(),
        &intent(Some(KIND_STATUS), Some("ACME")),
        &no_expectations(),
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
async fn reply_edit_at_fr_62_a_reply_to_looks_up_replied_message() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let out = run(
        &reply_msg(),
        &intent(Some(KIND_STATUS), None),
        &no_expectations(),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    assert!(reply_text(&out).contains("T-0001"));
    assert_eq!(lookup.msg_calls(), vec![OLD.to_owned()]);
    assert!(lookup.party_calls().is_empty());
}

#[tokio::test]
async fn reply_edit_at_fr_62_a_party_raw_used_without_party_match() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let mut i = intent(Some(KIND_STATUS), None);
    i.party_raw = Some("ACME".to_owned());
    let out = run(
        &msg(),
        &i,
        &no_expectations(),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    assert!(reply_text(&out).contains("T-0001"));
    assert_eq!(lookup.party_calls(), vec![(P1, None)]);
}

#[tokio::test]
async fn reply_edit_at_fr_62_a_unknown_party_asks() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let out = run(
        &msg(),
        &intent(Some(KIND_STATUS), Some("NOBODY")),
        &no_expectations(),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    ask_question(&out);
    assert!(lookup.party_calls().is_empty());
}

#[tokio::test]
async fn reply_edit_at_fr_62_a_ambiguous_party_asks() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let out = run(
        &msg(),
        &intent(Some(KIND_STATUS), Some("TWIN")),
        &no_expectations(),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    ask_question(&out);
    assert!(lookup.party_calls().is_empty());
}

#[tokio::test]
async fn reply_edit_at_fr_62_a_no_party_no_reply_asks() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let out = run(
        &msg(),
        &intent(Some(KIND_STATUS), None),
        &no_expectations(),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    ask_question(&out);
    assert!(lookup.party_calls().is_empty() && lookup.msg_calls().is_empty());
}

/// Trade service with zero expectations: any call fails the test (FR-62 status writes nothing).
fn no_expectations() -> MockTradeService {
    MockTradeService::new()
}
