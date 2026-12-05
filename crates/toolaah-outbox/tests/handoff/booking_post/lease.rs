//! 10 s `clock_timestamp` lease (txn §4; R2-4): a handed booking row gets `claim_until =
//! clock_timestamp() + 10 s`, and `lease_remaining_ms` is read from `clock_timestamp()` at response
//! build, even when `txn_now()` lags behind.

use std::time::Duration;

use toolaah_outbox::booking_post::BookingPostStore;
use toolaah_outbox::booking_post::handoff::on_handed;
use toolaah_outbox::booking_post::txn::classify_fail::lease_remaining_ms;

use super::Fx;

#[tokio::test]
async fn booking_post_handed_lease_is_clock_timestamp_plus_10s() {
    let fx = Fx::new();
    let (_, row) = fx.intent("k1").await;
    fx.store.edit(|d| d.hand_out(row, fx.now()));
    fx.clock.advance(Duration::from_secs(4));
    fx.store.set_txn_skew_micros(-5_000_000);
    let tx = fx.store.begin().await.unwrap();
    let txn_now = fx.store.txn_now(&tx);
    drop(tx);
    assert!(txn_now < fx.now(), "clock_timestamp runs ahead of txn_now");

    let handed = on_handed(&fx.store, row).await.unwrap();
    let want = fx.now().checked_add(Duration::from_secs(10)).unwrap();
    assert_eq!(handed.claim_until, want);
    assert_eq!(fx.outbox(row).claim_until, Some(want));
    assert_eq!(handed.lease_remaining_ms, 10_000);

    fx.clock.advance(Duration::from_millis(3_250));
    assert_eq!(lease_remaining_ms(&fx.store, handed.claim_until), 6_750);
    fx.clock.advance(Duration::from_secs(30));
    assert_eq!(lease_remaining_ms(&fx.store, handed.claim_until), 0);
}

#[tokio::test]
async fn booking_post_lease_of_a_row_not_claimed_is_2014() {
    let fx = Fx::new();
    let (_, row) = fx.intent("k1").await;
    let before = fx.store.snapshot();
    assert_eq!(
        on_handed(&fx.store, row).await.unwrap_err().code_num(),
        2014
    );
    assert_eq!(fx.store.snapshot(), before);
}
