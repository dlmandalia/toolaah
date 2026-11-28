//! Every `Err` comes back as received, with no retry and nothing written (04-lld/00-error-codes §1).

use toolaah_ports::{Error, ErrorCode, MockAliasMatcher, MockNotify, MockTradeService, WriteCtx};
use toolaah_types::Money;
use toolaah_wa_flow::reply_edit::{KIND_FILE, KIND_STATUS};

use crate::{
    FakeFiles, FakeTrades, aliases, doc, edited_msg, intent, msg, no_trade_writes, reply_msg, run,
    trade,
};

/// Trade service whose one `edit` fails with `code`; a second call fails the test.
fn edit_fails(code: ErrorCode) -> MockTradeService {
    let mut s = MockTradeService::new();
    s.expect_edit()
        .times(1)
        .returning(move |_: &WriteCtx, _, _, _| Err(Error::new(code, "edit failed")));
    s
}

fn premium_intent() -> toolaah_ports::Intent {
    let mut i = intent(None, None);
    i.premium = Some(Money::from_paise(60_000));
    i
}

#[tokio::test]
async fn reply_edit_errors_typed_zero_writes_version_stale_no_retry() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let err = run(
        &edited_msg(),
        &premium_intent(),
        &edit_fails(ErrorCode::VersionStale),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    assert_eq!(err.detail, "edit failed");
    // No re-read after the stale edit.
    assert_eq!(lookup.msg_calls().len(), 1);
}

#[tokio::test]
async fn reply_edit_errors_typed_zero_writes_ambiguous_from_edit() {
    let err = run(
        &reply_msg(),
        &premium_intent(),
        &edit_fails(ErrorCode::Ambiguous),
        &aliases(),
        &MockNotify::new(),
        &FakeTrades::with(vec![trade(1, "T-0001", 3)]),
        &FakeFiles::with(None),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::Ambiguous);
}

#[tokio::test]
async fn reply_edit_errors_typed_zero_writes_trade_lookup_fails_on_edit() {
    let err = run(
        &reply_msg(),
        &premium_intent(),
        &no_trade_writes(),
        &aliases(),
        &MockNotify::new(),
        &FakeTrades::failing(ErrorCode::Busy),
        &FakeFiles::with(None),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::Busy);
}

#[tokio::test]
async fn reply_edit_errors_typed_zero_writes_trade_lookup_fails_on_status() {
    let err = run(
        &msg(),
        &intent(Some(KIND_STATUS), Some("ACME")),
        &no_trade_writes(),
        &aliases(),
        &MockNotify::new(),
        &FakeTrades::failing(ErrorCode::Deadline),
        &FakeFiles::with(None),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::Deadline);
}

#[tokio::test]
async fn reply_edit_errors_typed_zero_writes_file_lookup_fails() {
    let err = run(
        &msg(),
        &intent(Some(KIND_FILE), Some("ACME")),
        &no_trade_writes(),
        &aliases(),
        &MockNotify::new(),
        &FakeTrades::with(Vec::new()),
        &FakeFiles::failing(ErrorCode::Internal),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
}

#[tokio::test]
async fn reply_edit_errors_typed_zero_writes_file_send_fails() {
    let mut notify = MockNotify::new();
    notify
        .expect_file_send()
        .times(1)
        .returning(|_| Err(Error::new(ErrorCode::NotFound, "no template")));
    let err = run(
        &msg(),
        &intent(Some(KIND_FILE), Some("ACME")),
        &no_trade_writes(),
        &aliases(),
        &notify,
        &FakeTrades::with(Vec::new()),
        &FakeFiles::with(Some(doc())),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn reply_edit_errors_typed_zero_writes_alias_error_passes_through() {
    let mut alias = MockAliasMatcher::new();
    alias
        .expect_match_alias()
        .returning(|_| Err(Error::new(ErrorCode::Internal, "matcher down")));
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let mut i = premium_intent();
    i.party_match = Some("ACME".to_owned());
    let err = run(
        &reply_msg(),
        &i,
        &no_trade_writes(),
        &alias,
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    assert!(lookup.msg_calls().is_empty());
}
