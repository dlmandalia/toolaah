//! Dispatch against the mocked ports M24 depends on, `NotMine`, and the no-error-code rule for WA text.

use toolaah_ports::{
    AliasMatcher, FixLine, MockNotify, MockTradeService, Notify, TradeService, WriteCtx,
};
use toolaah_types::{Money, Qty};
use toolaah_wa_flow::reply_edit::{Deps, KIND_FILE, KIND_STATUS, Outcome, handle};

use crate::{
    FakeFiles, FakeTrades, aliases, ask_question, assert_no_error_code, doc, edited_msg, intent,
    msg, no_trade_writes, reply_msg, reply_text, run, trade,
};

#[tokio::test]
async fn reply_edit_implements_port_against_mock_dyn_ports() {
    let mut svc = MockTradeService::new();
    svc.expect_edit()
        .times(1)
        .returning(|_: &WriteCtx, _, _, _| Ok(trade(1, "T-0001", 4)));
    let alias = aliases();
    let notify = MockNotify::new();
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let files = FakeFiles::with(None);
    let trades: &dyn TradeService = &svc;
    let alias: &dyn AliasMatcher = &alias;
    let notify: &dyn Notify = &notify;
    let deps = Deps {
        trades,
        alias,
        notify,
        lookup: &lookup,
        files: &files,
    };
    let mut i = intent(None, None);
    i.premium = Some(Money::from_paise(60_000));
    let out = handle(&edited_msg(), &i, &deps).await.unwrap();
    let text = reply_text(&out);
    assert!(text.contains("T-0001") && text.contains('4'), "{text}");
}

#[test]
fn reply_edit_implements_port_against_mock_kind_constants() {
    assert_eq!(KIND_STATUS, "status");
    assert_eq!(KIND_FILE, "file");
}

#[tokio::test]
async fn reply_edit_implements_port_against_mock_not_mine_unknown_kind() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let files = FakeFiles::with(Some(doc()));
    let out = run(
        &msg(),
        &intent(Some("trade"), Some("ACME")),
        &no_trade_writes(),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &files,
    )
    .await
    .unwrap();
    assert_eq!(out, Outcome::NotMine);
    assert!(lookup.msg_calls().is_empty() && lookup.party_calls().is_empty());
    assert!(files.calls().is_empty());
}

#[tokio::test]
async fn reply_edit_implements_port_against_mock_not_mine_no_kind() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let out = run(
        &msg(),
        &intent(None, None),
        &no_trade_writes(),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    assert_eq!(out, Outcome::NotMine);
}

#[tokio::test]
async fn reply_edit_implements_port_against_mock_not_mine_mcx_only() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let mut i = intent(None, None);
    i.mcx = Some(Money::from_paise(7_000_000));
    let out = run(
        &reply_msg(),
        &i,
        &no_trade_writes(),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    assert_eq!(out, Outcome::NotMine);
    assert!(lookup.msg_calls().is_empty());
}

#[tokio::test]
async fn reply_edit_implements_port_against_mock_not_mine_fix_lines_only() {
    let lookup = FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let mut i = intent(None, None);
    i.fix_lines = Some(vec![FixLine::default()]);
    let out = run(
        &reply_msg(),
        &i,
        &no_trade_writes(),
        &aliases(),
        &MockNotify::new(),
        &lookup,
        &FakeFiles::with(None),
    )
    .await
    .unwrap();
    assert_eq!(out, Outcome::NotMine);
}

/// Drives every Reply and Ask path once and checks none shows an error code (04-lld/01-budgets-edge M24).
#[tokio::test]
async fn reply_edit_wa_text_has_no_error_code() {
    let one = || FakeTrades::with(vec![trade(1, "T-0001", 3)]);
    let two = || FakeTrades::with(vec![trade(1, "T-0001", 3), trade(2, "T-0002", 1)]);
    let none = || FakeTrades::with(Vec::new());
    let status = intent(Some(KIND_STATUS), Some("ACME"));
    let file = intent(Some(KIND_FILE), Some("ACME"));
    let mut premium = intent(None, None);
    premium.premium = Some(Money::from_paise(60_000));
    let mut unsure = premium.clone();
    unsure.unsure_fields = vec!["premium".to_owned()];
    let mut same = intent(None, None);
    same.premium = Some(Money::from_paise(50_000));
    let mut twin = intent(None, Some("TWIN"));
    twin.premium = Some(Money::from_paise(60_000));
    let mut no_unit = intent(None, None);
    no_unit.qty = Some(Qty::from_e4(20_000));

    let mut outs = Vec::new();
    let n = MockNotify::new;
    for (m, i, l) in [
        (msg(), status.clone(), one()),
        (msg(), status.clone(), none()),
        (msg(), status.clone(), two()),
        (msg(), intent(Some(KIND_STATUS), Some("NOBODY")), one()),
        (msg(), intent(Some(KIND_STATUS), Some("TWIN")), one()),
        (reply_msg(), premium.clone(), none()),
        (reply_msg(), premium.clone(), two()),
        (reply_msg(), unsure, one()),
        (reply_msg(), same, one()),
        (reply_msg(), twin, one()),
        (reply_msg(), no_unit, one()),
        (msg(), intent(Some(KIND_FILE), Some("NOBODY")), one()),
        (msg(), intent(Some(KIND_FILE), Some("TWIN")), one()),
    ] {
        outs.push(
            run(
                &m,
                &i,
                &no_trade_writes(),
                &aliases(),
                &n(),
                &l,
                &FakeFiles::with(None),
            )
            .await
            .unwrap(),
        );
    }
    outs.push(
        run(
            &msg(),
            &file,
            &no_trade_writes(),
            &aliases(),
            &n(),
            &one(),
            &FakeFiles::with(None),
        )
        .await
        .unwrap(),
    );
    let mut svc = MockTradeService::new();
    svc.expect_edit()
        .times(1)
        .returning(|_: &WriteCtx, _, _, _| Ok(trade(1, "T-0001", 4)));
    outs.push(
        run(
            &reply_msg(),
            &premium,
            &svc,
            &aliases(),
            &n(),
            &one(),
            &FakeFiles::with(None),
        )
        .await
        .unwrap(),
    );

    let mut asks = 0;
    let mut replies = 0;
    for out in &outs {
        assert_no_error_code(out);
        match out {
            Outcome::Ask { .. } => {
                ask_question(out);
                asks += 1;
            }
            Outcome::Reply { .. } => {
                reply_text(out);
                replies += 1;
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!((asks, replies), (11, 4));
}
