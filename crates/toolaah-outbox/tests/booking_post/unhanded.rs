//! Unhanded-60s scan (txn §4; G7-8): one `unhanded_60s` alert per row NEW for more than 60 s by
//! `clock_timestamp()`; the row stays SENDING and the outbox row unchanged.

use std::time::Duration;

use toolaah_outbox::booking_post::txn::unhanded_scan;
use toolaah_outbox::booking_post::{AlertKind, BpState, OutboxState};

use super::Fx;

#[tokio::test]
async fn booking_post_unhanded_60s_scan_raises_one_alert() {
    let fx = Fx::new();
    let (id, row) = fx.intent("k1").await;
    let outbox = fx.outbox(row);

    fx.clock.advance(Duration::from_secs(59));
    let none = in_tx!(fx.store, tx => unhanded_scan::run(&fx.store, tx)).unwrap();
    assert!(none.is_empty(), "59 s is not unhanded");
    assert!(fx.store.snapshot().alerts.is_empty());

    fx.clock.advance(Duration::from_secs(2));
    let raised = in_tx!(fx.store, tx => unhanded_scan::run(&fx.store, tx)).unwrap();
    assert_eq!(raised, vec![id]);
    let again = in_tx!(fx.store, tx => unhanded_scan::run(&fx.store, tx)).unwrap();
    assert!(again.is_empty(), "insert-once");

    let snap = fx.store.snapshot();
    assert_eq!(snap.alerts.len(), 1);
    assert_eq!(snap.alerts[0].kind, AlertKind::Unhanded60s);
    assert_eq!(fx.bp(id).state, BpState::Sending);
    assert_eq!(fx.outbox(row), outbox);
    assert_eq!(fx.outbox(row).state, OutboxState::New);
}
