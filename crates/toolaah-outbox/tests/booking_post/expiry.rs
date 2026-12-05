//! Expiry never NEW (txn §4; R2-4, R2-5, P4, P7; FR-147): the sweeper and `/unknown` end the row
//! SEND_UNKNOWN with the outbox row terminal UNKNOWN; nothing goes back to NEW or resends; the lease
//! is judged by `clock_timestamp()`, never `txn_now()`.

use std::time::Duration;

use toolaah_outbox::booking_post::txn::expire::{self, Unknown};
use toolaah_outbox::booking_post::{AlertKind, BpState, MemData, OutboxState};

use super::Fx;

fn no_new_rows(snap: &MemData) {
    assert!(
        !snap.outbox.iter().any(|r| r.state == OutboxState::New),
        "an outbox row of this kind is NEW: {:?}",
        snap.outbox
    );
}

#[tokio::test]
async fn booking_post_sweeper_expires_to_unknown_and_never_resends() {
    let fx = Fx::new();
    let (id, row) = fx.send_unknown("k1").await;
    let snap = fx.store.snapshot();
    assert_eq!(fx.bp(id).state, BpState::SendUnknown);
    assert_eq!(fx.outbox(row).state, OutboxState::Unknown);
    assert_eq!(snap.outbox.len(), 1);
    no_new_rows(&snap);
    assert!(
        snap.alerts
            .iter()
            .any(|a| a.booking_post_id == id && a.kind == AlertKind::SendUnknown)
    );

    fx.clock.advance(Duration::from_secs(60));
    assert!(expire::sweep(&fx.store).await.unwrap().is_empty());
    assert_eq!(fx.store.snapshot(), snap, "a second sweep does not resend");
}

#[tokio::test]
async fn booking_post_unknown_report_expires_to_unknown() {
    let fx = Fx::new();
    let (id, row) = fx.intent("k1").await;
    fx.hand(row);
    let req = Unknown {
        outbox_id: row,
        attempt_no: 1,
    };
    let got = in_tx!(fx.store, tx => expire::unknown(&fx.store, tx, req)).unwrap();
    assert_eq!(got, id);
    assert_eq!(fx.bp(id).state, BpState::SendUnknown);
    assert_eq!(fx.outbox(row).state, OutboxState::Unknown);
    let snap = fx.store.snapshot();
    no_new_rows(&snap);
    assert_eq!(snap.outbox.len(), 1);

    let again = in_tx!(fx.store, tx => expire::unknown(&fx.store, tx, req)).unwrap_err();
    assert_eq!(again.code_num(), 2014, "stale /unknown");
    assert_eq!(fx.store.snapshot(), snap);
}

#[tokio::test]
async fn booking_post_sweeper_uses_clock_timestamp_not_txn_now() {
    let fx = Fx::new();
    let (id, row) = fx.intent("k1").await;
    fx.hand(row);
    fx.clock.advance(Duration::from_secs(5));
    fx.store.set_txn_skew_micros(20_000_000);
    let before = fx.store.snapshot();
    assert!(expire::sweep(&fx.store).await.unwrap().is_empty());
    assert_eq!(
        fx.store.snapshot(),
        before,
        "txn_now past claim_until is not expiry"
    );
    assert_eq!(fx.bp(id).state, BpState::Sending);

    fx.store.set_txn_skew_micros(0);
    fx.clock.advance(Duration::from_secs(6));
    assert_eq!(expire::sweep(&fx.store).await.unwrap(), vec![id]);
}

#[tokio::test]
async fn booking_post_unknown_with_old_attempt_is_2014() {
    let fx = Fx::new();
    let (_, row) = fx.intent("k1").await;
    fx.hand(row);
    let before = fx.store.snapshot();
    let req = Unknown {
        outbox_id: row,
        attempt_no: 7,
    };
    let err = in_tx!(fx.store, tx => expire::unknown(&fx.store, tx, req)).unwrap_err();
    assert_eq!(err.code_num(), 2014);
    assert_eq!(fx.store.snapshot(), before);
}
