//! AT-FR-111-a: a party's allotment file request gets the current file back in the same chat.

use toolaah_ports::{DocVersion, MockNotify};
use toolaah_wa_flow::reply_edit::{KIND_FILE, Outcome};

use crate::{
    CHAT, FakeFiles, FakeTrades, P1, aliases, ask_question, doc, intent, msg, no_trade_writes,
    reply_text, run,
};

fn caption_notify() -> MockNotify {
    let mut n = MockNotify::new();
    n.expect_file_send()
        .times(1)
        .withf(|d: &DocVersion| *d == doc())
        .returning(|_| Ok("Allotment ACME v3".to_owned()));
    n
}

#[tokio::test]
async fn reply_edit_at_fr_111_a_known_party_gets_file() {
    let files = FakeFiles::with(Some(doc()));
    let out = run(
        &msg(),
        &intent(Some(KIND_FILE), Some("ACME")),
        &no_trade_writes(),
        &aliases(),
        &caption_notify(),
        &FakeTrades::with(Vec::new()),
        &files,
    )
    .await
    .unwrap();
    let d = doc();
    assert_eq!(
        out,
        Outcome::File {
            chat_jid: CHAT.to_owned(),
            doc_id: d.doc_id,
            ver: d.ver,
            asset_sha256: d.asset_sha256,
            caption: "Allotment ACME v3".to_owned(),
        }
    );
    assert_eq!(files.calls(), vec![P1]);
}

#[tokio::test]
async fn reply_edit_at_fr_111_a_unknown_party_asks() {
    let files = FakeFiles::with(Some(doc()));
    let out = run(
        &msg(),
        &intent(Some(KIND_FILE), Some("NOBODY")),
        &no_trade_writes(),
        &aliases(),
        &MockNotify::new(),
        &FakeTrades::with(Vec::new()),
        &files,
    )
    .await
    .unwrap();
    ask_question(&out);
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn reply_edit_at_fr_111_a_ambiguous_party_asks() {
    let files = FakeFiles::with(Some(doc()));
    let out = run(
        &msg(),
        &intent(Some(KIND_FILE), Some("TWIN")),
        &no_trade_writes(),
        &aliases(),
        &MockNotify::new(),
        &FakeTrades::with(Vec::new()),
        &files,
    )
    .await
    .unwrap();
    ask_question(&out);
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn reply_edit_at_fr_111_a_no_party_asks() {
    let out = run(
        &msg(),
        &intent(Some(KIND_FILE), None),
        &no_trade_writes(),
        &aliases(),
        &MockNotify::new(),
        &FakeTrades::with(Vec::new()),
        &FakeFiles::with(Some(doc())),
    )
    .await
    .unwrap();
    ask_question(&out);
}

#[tokio::test]
async fn reply_edit_at_fr_111_a_no_file_replies() {
    let out = run(
        &msg(),
        &intent(Some(KIND_FILE), Some("ACME")),
        &no_trade_writes(),
        &aliases(),
        &MockNotify::new(),
        &FakeTrades::with(Vec::new()),
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    assert!(reply_text(&out).contains("no allotment file"));
}
