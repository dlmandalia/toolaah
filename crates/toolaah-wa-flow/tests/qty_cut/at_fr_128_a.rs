//! AT-FR-128-a (M24 part): a cut from X answered by member Y. The hand-off carries all six payload
//! fields with sender X; the confirm gets Y only as the claim; M20 never sees the answer.

use toolaah_ports::Source;
use toolaah_wa_flow::qty_cut::{InboundAskKind, QtyCutRouter};

use crate::{QTY, SQOFF, TRADE, VERSION, X, Y, answer, cut, no_m20, settle};

#[tokio::test]
async fn qty_cut_at_fr_128_a() {
    let asks = no_m20();
    let (m38, rec) = settle(1, 1);
    let router = QtyCutRouter::new(&asks, &m38);

    let opened = router.qty_cut(&cut("wamid.CUT1")).await.unwrap();

    // Hand-off: trade id, trade.version, qty, sq-off MCX, cut msg id and sender X.
    let cuts = rec.cuts();
    assert_eq!(cuts.len(), 1);
    let h = &cuts[0];
    assert_eq!(h.trade, TRADE);
    assert_eq!(h.expected, Some(VERSION));
    assert_eq!(h.cut.qty, QTY);
    assert_eq!(h.cut.sqoff_mcx_paise, SQOFF);
    assert_eq!(h.ctx.msg_id.as_deref(), Some("wamid.CUT1"));
    assert_eq!(h.ctx.actor, X);
    assert_eq!(h.ctx.source, Source::Wa);

    // Y answers: the confirm's claim is Y and Y's message, never X.
    router
        .answer(&answer(
            opened.id,
            InboundAskKind::SettlePrem,
            r#"{"prem":750}"#,
            Y,
            "wamid.ANSY",
        ))
        .await
        .unwrap();
    let confirms = rec.confirms();
    assert_eq!(confirms.len(), 1);
    let c = &confirms[0];
    assert_eq!(c.ask, opened.id);
    assert_eq!(c.answer, r#"{"prem":750}"#);
    assert_eq!(c.ctx.actor, Y);
    assert_ne!(c.ctx.actor, X);
    assert_eq!(c.ctx.msg_id.as_deref(), Some("wamid.ANSY"));
    assert_eq!(c.ctx.source, Source::Wa);
    // X is still the hand-off sender after Y confirmed.
    assert_eq!(rec.cuts()[0].ctx.actor, X);
}
