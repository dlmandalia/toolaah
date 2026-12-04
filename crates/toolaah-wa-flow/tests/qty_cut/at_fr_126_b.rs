//! AT-FR-126-b (M24 part): a `qty_cut` with no answer opens the `settle_prem` ask through M38 once
//! and confirms nothing; an M38 open error comes back unchanged with 0 confirm and 0 M20 calls.

use toolaah_ports::ErrorCode;
use toolaah_types::AskId;
use toolaah_wa_flow::qty_cut::QtyCutRouter;

use crate::{FIRST_ASK, cut, no_m20, settle, settle_open_fails};

#[tokio::test]
async fn qty_cut_at_fr_126_b() {
    // No answer: one open-settle-ask, 0 confirm, 0 M20.
    let asks = no_m20();
    let (m38, rec) = settle(1, 0);
    let router = QtyCutRouter::new(&asks, &m38);
    let opened = router.qty_cut(&cut("wamid.CUT1")).await.unwrap();
    assert_eq!(opened.id, AskId::new(FIRST_ASK));
    assert_eq!(opened.q_no, format!("Q-{FIRST_ASK:03}"));
    assert_eq!(rec.cuts().len(), 1);
    assert!(rec.confirms().is_empty());

    // M38 rejects the open: the error comes back as received, nothing else is called.
    let asks = no_m20();
    let (m38, rec) = settle_open_fails(ErrorCode::VersionStale);
    let router = QtyCutRouter::new(&asks, &m38);
    let err = router.qty_cut(&cut("wamid.CUT2")).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    assert_eq!(err.detail, "open failed");
    assert_eq!(rec.cuts().len(), 1);
    assert!(rec.confirms().is_empty());
}
