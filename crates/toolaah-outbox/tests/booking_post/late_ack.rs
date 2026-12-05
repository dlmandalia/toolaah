//! Late ack on UNKNOWN (R2-1, P14; txn §3): lease expiry, then ack -> exactly 1 entry.

use toolaah_outbox::booking_post::txn::ack_post::AckOutcome;
use toolaah_outbox::booking_post::{BpState, OutboxState};

use super::Fx;

#[tokio::test]
async fn lease_expiry_then_ack_posts_once_and_outbox_done() {
    let fx = Fx::new();
    let (id, row) = fx.send_unknown("k1").await;
    assert_eq!(fx.bp(id).state, BpState::SendUnknown);
    assert_eq!(fx.outbox(row).state, OutboxState::Unknown);

    let out = fx.ack(row).await;
    let AckOutcome::Posted { trade_id, .. } = out else {
        panic!("expected POSTED, got {out:?}");
    };
    let snap = fx.store.snapshot();
    assert_eq!(fx.bp(id).state, BpState::Posted);
    assert_eq!(snap.trades.len(), 1);
    assert_eq!(snap.trades[0].id, trade_id);
    assert_eq!(snap.trades[0].trade_day, fx.bp(id).trade_day);
    assert_eq!(fx.outbox(row).state, OutboxState::Done, "UNKNOWN -> DONE");

    let again = fx.ack(row).await;
    assert!(matches!(again, AckOutcome::Replay { .. }), "{again:?}");
    assert_eq!(fx.store.snapshot().trades.len(), 1);
}

#[tokio::test]
async fn ack_of_unknown_outbox_id_is_unlinked() {
    let fx = Fx::new();
    let out = fx.ack(toolaah_types::OutboxId::new(999)).await;
    assert_eq!(out, AckOutcome::Unlinked);
    assert!(fx.store.snapshot().booking_posts.is_empty());
}
