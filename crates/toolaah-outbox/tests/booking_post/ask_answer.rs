//! Ask-answer (txn §5 L3; -table.md §1 R3-3b): ACKED leaves only through a revalidated post, or
//! stays ACKED with a new ask.

use toolaah_outbox::booking_post::txn::ack_post::AckOutcome;
use toolaah_outbox::booking_post::txn::ask_answer::{self, Answer, AskAnswer};
use toolaah_outbox::booking_post::{AskState, BookingPostId, BpState};
use toolaah_types::AskId;

use super::Fx;

/// A device ack under an F6 conflict: ACKED with an open ask.
async fn acked(fx: &Fx) -> (BookingPostId, AskId) {
    let (id, row) = fx.intent("k1").await;
    fx.hand(row);
    fx.store.set_f6_conflict(true);
    let AckOutcome::F6Conflict { ask_id, .. } = fx.ack(row).await else {
        panic!("expected ACKED");
    };
    (id, ask_id)
}

async fn answer(fx: &Fx, id: BookingPostId, ask_id: AskId, answer: Answer) -> AckOutcome {
    let req = AskAnswer { id, ask_id, answer };
    in_tx!(fx.store, tx => ask_answer::run(&fx.store, tx, req)).unwrap()
}

fn ask_state(fx: &Fx, ask: AskId) -> AskState {
    fx.store
        .snapshot()
        .asks
        .into_iter()
        .find(|a| a.id == ask)
        .unwrap()
        .state
}

#[tokio::test]
async fn booking_post_answer_same_posts_after_revalidation() {
    let fx = Fx::new();
    let (id, ask) = acked(&fx).await;
    fx.store.set_f6_conflict(false);
    let out = answer(&fx, id, ask, Answer::Same).await;
    assert!(matches!(out, AckOutcome::Posted { .. }), "{out:?}");
    assert_eq!(fx.bp(id).state, BpState::Posted);
    assert_eq!(ask_state(&fx, ask), AskState::Answered);
    assert_eq!(fx.store.snapshot().trades.len(), 1);
}

#[tokio::test]
async fn booking_post_answer_distinct_bumps_dup_seq_then_posts() {
    let fx = Fx::new();
    let (id, row) = fx.intent("k1").await;
    let day = fx.bp(id).trade_day;
    fx.store.edit(|d| d.seed_trade(b"dup-k1", 0, day));
    fx.hand(row);
    let AckOutcome::F6Conflict { ask_id, .. } = fx.ack(row).await else {
        panic!("expected ACKED on the dup trade");
    };
    let out = answer(&fx, id, ask_id, Answer::Distinct).await;
    assert!(matches!(out, AckOutcome::Posted { .. }), "{out:?}");
    let bp = fx.bp(id);
    assert_eq!((bp.state, bp.dup_seq), (BpState::Posted, 1));
}

#[tokio::test]
async fn booking_post_answer_same_with_f6_changed_again_stays_acked() {
    let fx = Fx::new();
    let (id, ask) = acked(&fx).await;
    let out = answer(&fx, id, ask, Answer::Same).await;
    let AckOutcome::F6Conflict {
        ask_id: new_ask, ..
    } = out
    else {
        panic!("expected a new ask, got {out:?}");
    };
    assert_ne!(new_ask, ask);
    assert_eq!(fx.bp(id).state, BpState::Acked);
    assert_eq!(ask_state(&fx, ask), AskState::Expired);
    assert_eq!(ask_state(&fx, new_ask), AskState::Open);
    assert!(fx.store.snapshot().trades.is_empty());
}

#[tokio::test]
async fn booking_post_answer_to_an_expired_ask_stays_acked() {
    let fx = Fx::new();
    let (id, ask) = acked(&fx).await;
    fx.store.set_f6_conflict(false);
    fx.store.edit(|d| {
        let row = d.asks.iter_mut().find(|a| a.id == ask).unwrap();
        row.state = AskState::Expired;
    });
    let out = answer(&fx, id, ask, Answer::Same).await;
    let AckOutcome::F6Conflict {
        ask_id: new_ask, ..
    } = out
    else {
        panic!("an expired ask must not post: {out:?}");
    };
    assert_ne!(new_ask, ask);
    assert_eq!(fx.bp(id).state, BpState::Acked);
    assert_eq!(ask_state(&fx, new_ask), AskState::Open);
    assert!(fx.store.snapshot().trades.is_empty());
}

#[tokio::test]
async fn booking_post_answer_to_a_stale_ask_id_stays_acked_with_new_ask() {
    let fx = Fx::new();
    let (id, ask) = acked(&fx).await;
    fx.store.set_f6_conflict(false);
    let stale = AskId::new(ask.get() + 1000);
    let out = answer(&fx, id, stale, Answer::Same).await;
    let AckOutcome::F6Conflict {
        ask_id: new_ask, ..
    } = out
    else {
        panic!("a stale ask must not post: {out:?}");
    };
    assert_eq!(fx.bp(id).state, BpState::Acked);
    assert_eq!(ask_state(&fx, ask), AskState::Expired);
    assert_eq!(ask_state(&fx, new_ask), AskState::Open);
    assert!(fx.store.snapshot().trades.is_empty());
}
