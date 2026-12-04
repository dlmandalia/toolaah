//! AT-FR-128-b (M24 part): a cut with no `settle_prem` answer confirms nothing and touches no M20;
//! the router has no outbox path, so nothing is posted. A rejected confirm is returned with no M20
//! fallback, and an answer of any other kind goes to `Asks::answer` only.

use toolaah_ports::{AskKind, ErrorCode, MockAsks, MockSettleService, Source, WriteCtx};
use toolaah_types::AskId;
use toolaah_wa_flow::qty_cut::{InboundAskKind, QtyCutRouter, Routed};

use crate::{Y, answer, cut, no_m20, settle, settle_confirm_fails};

#[tokio::test]
async fn qty_cut_at_fr_128_b() {
    // Cut, no answer: 0 confirm, 0 M20, no post.
    let asks = no_m20();
    let (m38, rec) = settle(1, 0);
    let router = QtyCutRouter::new(&asks, &m38);
    router.qty_cut(&cut("wamid.CUT1")).await.unwrap();
    assert!(rec.confirms().is_empty());

    // M38 rejects the confirm: the error comes back, M20 is not tried.
    let asks = no_m20();
    let (m38, rec) = settle_confirm_fails(ErrorCode::VersionStale);
    let router = QtyCutRouter::new(&asks, &m38);
    let err = router
        .answer(&answer(
            AskId::new(101),
            InboundAskKind::SettlePrem,
            "{}",
            Y,
            "wamid.ANS1",
        ))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    assert_eq!(err.detail, "confirm failed");
    assert_eq!(rec.confirms().len(), 1);

    // Any other ask kind: one `Asks::answer` with the answer's WriteCtx, 0 M38 calls.
    let mut asks = MockAsks::new();
    asks.expect_open().never();
    asks.expect_answer()
        .times(1)
        .withf(|ctx: &WriteCtx, id, text| {
            ctx.source == Source::Wa
                && ctx.actor == Y
                && ctx.msg_id.as_deref() == Some("wamid.ANS2")
                && *id == AskId::new(55)
                && text == "yes"
        })
        .returning(|_, _, _| Ok(()));
    let mut m38 = MockSettleService::new();
    m38.expect_qty_cut().never();
    m38.expect_confirm().never();
    let router = QtyCutRouter::new(&asks, &m38);
    let out = router
        .answer(&answer(
            AskId::new(55),
            InboundAskKind::Ask(AskKind::Do),
            "yes",
            Y,
            "wamid.ANS2",
        ))
        .await
        .unwrap();
    assert_eq!(out, Routed::Answered);
}
