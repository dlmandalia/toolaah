//! Classify-fail (txn §4 L4; R2-10): SENDING -> HELD_UNPOSTED + `held` alert, outbox NEW -> RETIRED;
//! any other state is 2014 with no writes.

use toolaah_outbox::booking_post::handoff::on_classify_fail;
use toolaah_outbox::booking_post::{AlertKind, BpState, OutboxState};

use super::Fx;

#[tokio::test]
async fn booking_post_classify_fail_holds_and_retires() {
    let fx = Fx::new();
    let (id, row) = fx.intent("k1").await;
    assert_eq!(on_classify_fail(&fx.store, row).await.unwrap(), id);
    let snap = fx.store.snapshot();
    assert_eq!(fx.bp(id).state, BpState::HeldUnposted);
    assert_eq!(fx.outbox(row).state, OutboxState::Retired);
    assert_eq!(snap.alerts.len(), 1);
    assert_eq!(snap.alerts[0].kind, AlertKind::Held);
}

#[tokio::test]
async fn booking_post_classify_fail_not_sending_is_2014_with_no_writes() {
    let fx = Fx::new();
    let (_, row) = fx.intent("k1").await;
    on_classify_fail(&fx.store, row).await.unwrap();
    let before = fx.store.snapshot();
    let err = on_classify_fail(&fx.store, row).await.unwrap_err();
    assert_eq!(err.code_num(), 2014);
    assert_eq!(fx.store.snapshot(), before);
}

#[tokio::test]
async fn booking_post_classify_fail_alert_failure_still_holds() {
    let fx = Fx::new();
    let (id, row) = fx.intent("k1").await;
    fx.store.set_fail_alerts(true);
    on_classify_fail(&fx.store, row).await.unwrap();
    assert_eq!(fx.bp(id).state, BpState::HeldUnposted);
    assert!(fx.store.snapshot().alerts.is_empty());
}
