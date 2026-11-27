use toolaah_do::issue::DoStore;
use toolaah_ports::{DoCreate, ErrorCode};

use crate::{VAULT, block_on, ctx, t, world};

/// AT-FR-25-a: a delivery whose trade has no DO fails the check.
#[test]
fn issue_at_fr_25_a_delivery_needs_do() {
    let (issuer, store, _) = world();
    store.trade(1, "GST/26-27/77");
    store.trade(2, "GST/26-27/77");
    store.trade(3, "GST/26-27/90");

    let r = block_on(issuer.pack(&ctx(), DoCreate::new(vec![t(2), t(1)], VAULT))).unwrap();
    assert_eq!(block_on(issuer.ensure_issued_do(t(1))).unwrap(), r);
    assert_eq!(block_on(issuer.ensure_issued_do(t(2))).unwrap(), r);
    assert_eq!(
        block_on(store.issued_do_for_trade(t(1))).unwrap(),
        Some(r)
    );

    store.reset();
    let err = block_on(issuer.ensure_issued_do(t(3))).unwrap_err();
    assert_eq!(err.code, ErrorCode::BlockedDo);
    assert_eq!(err.code.num(), 2006);
    assert!(err.detail.contains('3'), "{err:?}");
    assert_eq!(store.calls(), ["issued_do_for_trade"]);
    assert_eq!(store.writes(), 0);
}
