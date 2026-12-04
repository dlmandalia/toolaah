//! AT-FR-126-c (M24 part): two cuts on the same trade open two asks, each with its own cut msg id;
//! an answer to the first confirms the first ask only, and nothing is cached for the second.

use toolaah_types::AskId;
use toolaah_wa_flow::qty_cut::{InboundAskKind, QtyCutRouter};

use crate::{FIRST_ASK, X, answer, cut, no_m20, settle};

#[tokio::test]
async fn qty_cut_at_fr_126_c() {
    let asks = no_m20();
    let (m38, rec) = settle(2, 1);
    let router = QtyCutRouter::new(&asks, &m38);

    let first = router.qty_cut(&cut("wamid.CUT1")).await.unwrap();
    let second = router.qty_cut(&cut("wamid.CUT2")).await.unwrap();
    assert_eq!(first.id, AskId::new(FIRST_ASK));
    assert_eq!(second.id, AskId::new(FIRST_ASK + 1));

    let cuts = rec.cuts();
    assert_eq!(cuts.len(), 2);
    assert_eq!(cuts[0].ctx.msg_id.as_deref(), Some("wamid.CUT1"));
    assert_eq!(cuts[1].ctx.msg_id.as_deref(), Some("wamid.CUT2"));
    for c in &cuts {
        assert_eq!(c.trade, crate::TRADE);
        assert_eq!(c.ctx.actor, X);
    }
    assert!(rec.confirms().is_empty());

    // Only the first ask's answer arrives: one confirm, for the first ask only.
    router
        .answer(&answer(
            first.id,
            InboundAskKind::SettlePrem,
            r#"{"prem":500}"#,
            X,
            "wamid.ANS1",
        ))
        .await
        .unwrap();
    let confirms = rec.confirms();
    assert_eq!(confirms.len(), 1);
    assert_eq!(confirms[0].ask, first.id);
    assert_eq!(confirms[0].answer, r#"{"prem":500}"#);
    assert!(confirms.iter().all(|c| c.ask != second.id));
    // `MockAsks` (never) and `MockSettleService` (2 opens, 1 confirm) verify the rest on drop.
}
