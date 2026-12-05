//! CAS / NFR-17 (-table.md §2; txn §2-3; L2, R2-6): duplicate intents and repeat acks replay the
//! first result with no writes; every edge is a CAS with `version + 1` and one FR-2 event; the fake
//! rejects edges outside the table like T3.

use toolaah_clock::IstDate;
use toolaah_outbox::booking_post::txn::ack_post::AckOutcome;
use toolaah_outbox::booking_post::txn::intent::{self, IntentOutcome};
use toolaah_outbox::booking_post::{
    AskState, BookingPostError, BookingPostStore, BpPatch, BpState, OutboxState,
};
use toolaah_ports::ErrorCode;
use toolaah_types::Version;

use super::{Fx, T0};

#[tokio::test]
async fn intent_twice_same_idem_key_one_row_one_outbox() {
    let fx = Fx::new();
    let (id, row) = fx.intent("k1").await;
    let before = fx.store.snapshot();
    let again = in_tx!(fx.store, tx => intent::run(&fx.store, tx, &fx.clock, Fx::req("k1")));
    assert_eq!(
        again.unwrap(),
        IntentOutcome::Replay {
            id,
            state: BpState::Sending
        }
    );
    let after = fx.store.snapshot();
    assert_eq!(after, before, "a duplicate intent writes nothing");
    assert_eq!(after.booking_posts.len(), 1);
    assert_eq!(after.outbox.len(), 1);
    let bp = fx.bp(id);
    assert_eq!(bp.attempt_seq, 1);
    assert_eq!(bp.trade_day, IstDate::from_utc(T0));
    let out = fx.outbox(row);
    assert_eq!((out.attempt_no, out.state), (1, OutboxState::New));
    assert_eq!(out.idem_key, "k1");
    assert!(after.trades.is_empty(), "intent writes no trade (FR-143)");
}

#[tokio::test]
async fn intent_same_dup_key_other_idem_key_holds_with_ask() {
    let fx = Fx::new();
    let (id, _) = fx.intent("k1").await;
    let mut other = Fx::req("k2");
    other.dup_key = Fx::req("k1").dup_key;
    let out = in_tx!(fx.store, tx => intent::run(&fx.store, tx, &fx.clock, other)).unwrap();
    let IntentOutcome::DupHeld { ask_id } = out else {
        panic!("expected hold + ask, got {out:?}");
    };
    let snap = fx.store.snapshot();
    assert_eq!(snap.booking_posts.len(), 1);
    assert_eq!(snap.outbox.len(), 1);
    let ask = snap.asks.iter().find(|a| a.id == ask_id).unwrap();
    assert_eq!((ask.booking_post_id, ask.state), (Some(id), AskState::Open));
}

#[tokio::test]
async fn booking_post_repeat_ack_after_posted_returns_first_result() {
    let fx = Fx::new();
    let (id, row) = fx.intent("k1").await;
    fx.hand(row);
    let first = fx.ack(row).await;
    let AckOutcome::Posted { trade_id, .. } = first else {
        panic!("expected POSTED, got {first:?}");
    };
    let before = fx.store.snapshot();
    let version = fx.bp(id).version;
    let again = fx.ack(row).await;
    assert_eq!(
        again,
        AckOutcome::Replay {
            id,
            state: BpState::Posted,
            trade_id: Some(trade_id)
        }
    );
    let after = fx.store.snapshot();
    assert_eq!(after, before, "re-ack after POSTED writes nothing (L2)");
    assert_eq!(fx.bp(id).version, version);
    assert_eq!(after.trades.len(), 1);
}

#[tokio::test]
async fn every_edge_is_one_cas_with_version_plus_one_and_one_event() {
    let fx = Fx::new();
    let (id, row) = fx.intent("k1").await;
    assert_eq!(fx.store.snapshot().events.len(), 1, "insert event");
    fx.hand(row);
    fx.ack(row).await;
    let snap = fx.store.snapshot();
    let bp = fx.bp(id);
    assert_eq!(bp.state, BpState::Posted);
    assert_eq!(bp.version, Version::new(2));
    assert_eq!(snap.events.len(), 2);
    let last = snap.events.last().unwrap();
    assert_eq!(
        (last.from, last.to, last.version),
        (Some(BpState::Sending), BpState::Posted, Version::new(2))
    );
    assert_eq!(fx.outbox(row).state, OutboxState::Done);
    assert_eq!(snap.ledger_steps, 2);
    assert_eq!(snap.allocated.len(), 1);
}

#[tokio::test]
async fn fake_rejects_an_edge_outside_the_table_like_t3() {
    let fx = Fx::new();
    let (id, row) = fx.intent("k1").await;
    fx.hand(row);
    fx.ack(row).await;
    let version = fx.bp(id).version;
    let err = in_tx!(fx.store, tx => fx.store.cas(
        tx,
        id,
        &[BpState::Posted],
        version,
        BpPatch::to(BpState::Sending),
    ))
    .unwrap_err();
    assert_eq!(err, BookingPostError::Guard("bp_edge"));
    assert_eq!(err.code_num(), 2017);
}

#[tokio::test]
async fn cas_with_stale_version_matches_no_row() {
    let fx = Fx::new();
    let (id, _) = fx.intent("k1").await;
    let before = fx.store.snapshot();
    let out = in_tx!(fx.store, tx => fx.store.cas(
        tx,
        id,
        &[BpState::Sending],
        Version::new(9),
        BpPatch::to(BpState::SendUnknown),
    ));
    assert_eq!(out.unwrap(), None);
    assert_eq!(fx.store.snapshot(), before);
}

#[tokio::test]
async fn trade_unique_violation_rolls_back_to_savepoint_and_parks_acked() {
    let fx = Fx::new();
    let (id, row) = fx.intent("k1").await;
    fx.hand(row);
    fx.store.set_trade_unique_violation(true);
    let out = fx.ack(row).await;
    let AckOutcome::F6Conflict { ask_id, .. } = out else {
        panic!("expected ACKED + ask, got {out:?}");
    };
    let snap = fx.store.snapshot();
    let bp = fx.bp(id);
    assert_eq!(bp.state, BpState::Acked);
    assert_eq!(
        bp.version,
        Version::new(2),
        "the rolled-back POSTED CAS left no version"
    );
    assert!(snap.trades.is_empty());
    assert!(snap.asks.iter().any(|a| a.id == ask_id));
    assert_eq!(fx.outbox(row).state, OutboxState::Done);
    assert_eq!(snap.events.len(), 2, "one event for the ACKED edge only");
}

#[test]
fn booking_post_error_code_nums() {
    let cases = [
        (
            BookingPostError::State {
                cur: BpState::Sending,
            },
            2014,
        ),
        (BookingPostError::BullionPinned, 2015),
        (BookingPostError::SeenRequired, 2016),
        (BookingPostError::Guard("trg_bp_transition"), 2017),
        (BookingPostError::NotPresend, 2018),
        (BookingPostError::Version, 2001),
        (BookingPostError::Db(ErrorCode::QuorumLost), 3001),
        (BookingPostError::Db(ErrorCode::Busy), 3004),
        (BookingPostError::Db(ErrorCode::RetryExhausted), 3005),
        (BookingPostError::Db(ErrorCode::Held), 3006),
    ];
    for (err, code) in cases {
        assert_eq!(err.code_num(), code, "{err}");
    }
}
