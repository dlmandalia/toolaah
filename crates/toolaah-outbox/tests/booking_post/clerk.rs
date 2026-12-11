//! Human-ack revalidates F6 (txn §5; FR-147..FR-149; R2-5): mark-sent is the ack/post txn with
//! `ack_kind = 'clerk'`; resend and drop follow the -table.md §2 edges.

use toolaah_outbox::booking_post::txn::ack_post::AckOutcome;
use toolaah_outbox::booking_post::txn::clerk::{self, ClerkOutcome, MarkSent};
use toolaah_outbox::booking_post::{
    AckKind, AskState, BookingPostError, BookingPostId, BpState, OutboxState,
};
use toolaah_types::Version;

use super::Fx;

fn mark(fx: &Fx, id: BookingPostId, seen: bool) -> MarkSent {
    MarkSent {
        id,
        expected_version: fx.bp(id).version,
        user: "clerk1".to_owned(),
        seen_in_group: seen,
    }
}

async fn mark_sent(fx: &Fx, req: MarkSent) -> Result<AckOutcome, BookingPostError> {
    in_tx!(fx.store, tx => clerk::mark_sent(&fx.store, tx, &fx.clock, req))
}

async fn resend(fx: &Fx, id: BookingPostId) -> Result<ClerkOutcome, BookingPostError> {
    let v = fx.bp(id).version;
    in_tx!(fx.store, tx => clerk::resend(&fx.store, tx, id, v))
}

async fn drop(fx: &Fx, id: BookingPostId) -> Result<ClerkOutcome, BookingPostError> {
    let v = fx.bp(id).version;
    in_tx!(fx.store, tx => clerk::drop(&fx.store, tx, id, v))
}

#[tokio::test]
async fn booking_post_human_ack_with_f6_conflict_parks_acked_with_ask() {
    let fx = Fx::new();
    let (id, _) = fx.send_unknown("k1").await;
    fx.store.set_f6_conflict(true);
    let out = mark_sent(&fx, mark(&fx, id, true)).await.unwrap();
    let AckOutcome::F6Conflict { ask_id, .. } = out else {
        panic!("expected ACKED + ask, got {out:?}");
    };
    let snap = fx.store.snapshot();
    assert_eq!(fx.bp(id).state, BpState::Acked);
    assert!(snap.trades.is_empty());
    let ask = snap.asks.iter().find(|a| a.id == ask_id).unwrap();
    assert_eq!(ask.state, AskState::Open);
}

#[tokio::test]
async fn booking_post_human_ack_with_dup_trade_parks_acked() {
    let fx = Fx::new();
    let (id, _) = fx.send_unknown("k1").await;
    let day = fx.bp(id).trade_day;
    fx.store.edit(|d| d.seed_trade(b"dup-k1", 0, day));
    let out = mark_sent(&fx, mark(&fx, id, true)).await.unwrap();
    assert!(matches!(out, AckOutcome::F6Conflict { .. }), "{out:?}");
    assert_eq!(fx.store.snapshot().trades.len(), 1, "only the seeded trade");
}

#[tokio::test]
async fn booking_post_human_ack_without_conflict_posts_as_clerk() {
    let fx = Fx::new();
    let (id, row) = fx.send_unknown("k1").await;
    let out = mark_sent(&fx, mark(&fx, id, true)).await.unwrap();
    assert!(matches!(out, AckOutcome::Posted { .. }), "{out:?}");
    let bp = fx.bp(id);
    assert_eq!(bp.state, BpState::Posted);
    assert_eq!(bp.ack_kind, Some(AckKind::Clerk));
    assert_eq!(bp.acked_by.as_deref(), Some("clerk1"));
    assert_eq!(bp.seen_in_group, Some(true));
    assert_eq!(bp.ack_at, Some(fx.now()));
    assert_eq!(fx.store.snapshot().trades.len(), 1);
    assert_eq!(
        fx.outbox(row).state,
        OutboxState::Unknown,
        "clerk ack leaves UNKNOWN"
    );
}

#[tokio::test]
async fn booking_post_human_ack_from_held_unposted_posts() {
    let fx = Fx::new();
    let (id, row) = fx.intent("k1").await;
    toolaah_outbox::booking_post::handoff::on_classify_fail(&fx.store, row)
        .await
        .unwrap();
    let out = mark_sent(&fx, mark(&fx, id, true)).await.unwrap();
    assert!(matches!(out, AckOutcome::Posted { .. }), "{out:?}");
}

#[tokio::test]
async fn booking_post_mark_sent_not_seen_is_2016() {
    let fx = Fx::new();
    let (id, _) = fx.send_unknown("k1").await;
    let before = fx.store.snapshot();
    let err = mark_sent(&fx, mark(&fx, id, false)).await.unwrap_err();
    assert_eq!(err, BookingPostError::SeenRequired);
    assert_eq!(err.code_num(), 2016);
    assert_eq!(fx.store.snapshot(), before);
}

#[tokio::test]
async fn booking_post_mark_sent_while_sending_is_2014_and_stale_version_2001() {
    let fx = Fx::new();
    let (id, _) = fx.intent("k1").await;
    let err = mark_sent(&fx, mark(&fx, id, true)).await.unwrap_err();
    assert_eq!(err.code_num(), 2014);
    let (other, _) = fx.send_unknown("k2").await;
    let mut req = mark(&fx, other, true);
    req.expected_version = Version::new(99);
    assert_eq!(mark_sent(&fx, req).await.unwrap_err().code_num(), 2001);
}

#[tokio::test]
async fn booking_post_resend_while_sending_is_2014() {
    let fx = Fx::new();
    let (id, _) = fx.intent("k1").await;
    let before = fx.store.snapshot();
    let err = resend(&fx, id).await.unwrap_err();
    assert_eq!(
        err,
        BookingPostError::State {
            cur: BpState::Sending
        }
    );
    assert_eq!(err.code_num(), 2014);
    assert_eq!(fx.store.snapshot(), before);
}

#[tokio::test]
async fn booking_post_resend_from_send_unknown_queues_a_new_attempt() {
    let fx = Fx::new();
    let (id, row) = fx.send_unknown("k1").await;
    let out = resend(&fx, id).await.unwrap();
    let ClerkOutcome::Resent { outbox_id, .. } = out else {
        panic!("expected resend, got {out:?}");
    };
    let bp = fx.bp(id);
    assert_eq!(bp.state, BpState::Sending);
    assert_eq!(
        (bp.auto_attempts, bp.manual_resends, bp.attempt_seq),
        (0, 1, 2)
    );
    let next = fx.outbox(outbox_id);
    assert_eq!((next.attempt_no, next.state), (2, OutboxState::New));
    assert_eq!(next.idem_key, "k1");
    assert_eq!(fx.outbox(row).state, OutboxState::Unknown);
}

#[tokio::test]
async fn booking_post_drop_from_acked_is_2014() {
    let fx = Fx::new();
    let (id, _) = fx.send_unknown("k1").await;
    fx.store.set_f6_conflict(true);
    mark_sent(&fx, mark(&fx, id, true)).await.unwrap();
    assert_eq!(fx.bp(id).state, BpState::Acked);
    let before = fx.store.snapshot();
    let err = drop(&fx, id).await.unwrap_err();
    assert_eq!(err.code_num(), 2014);
    assert_eq!(fx.store.snapshot(), before);
    assert_eq!(resend(&fx, id).await.unwrap_err().code_num(), 2014);
}

#[tokio::test]
async fn booking_post_drop_from_send_unknown_retires_alerts() {
    let fx = Fx::new();
    let (id, _) = fx.send_unknown("k1").await;
    assert_eq!(drop(&fx, id).await.unwrap(), ClerkOutcome::Dropped { id });
    let snap = fx.store.snapshot();
    assert_eq!(fx.bp(id).state, BpState::Dropped);
    assert!(snap.alerts.iter().all(|a| a.retired_at.is_some()));
    assert!(
        snap.outbox
            .iter()
            .all(|r| !matches!(r.state, OutboxState::New | OutboxState::Claimed))
    );
}

#[tokio::test]
async fn booking_post_resend_or_drop_after_final_is_a_no_op() {
    let fx = Fx::new();
    let (id, row) = fx.intent("k1").await;
    fx.hand(row);
    fx.ack(row).await;
    let before = fx.store.snapshot();
    let noop = ClerkOutcome::NoOp {
        id,
        state: BpState::Posted,
    };
    assert_eq!(resend(&fx, id).await.unwrap(), noop);
    assert_eq!(drop(&fx, id).await.unwrap(), noop);
    assert_eq!(fx.store.snapshot(), before);
}
