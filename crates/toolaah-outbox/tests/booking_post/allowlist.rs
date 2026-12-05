//! Allowlist (txn §1 case (b); T6 mirror): removing `fr60_bullion_jid` while a row is live is 2015.

use toolaah_outbox::booking_post::txn::allowlist;
use toolaah_outbox::booking_post::{BookingPostError, BULLION_JID};

use super::Fx;

#[tokio::test]
async fn booking_post_allowlist_removing_bullion_jid_while_live_is_2015() {
    let fx = Fx::new();
    fx.intent("k1").await;
    let before = fx.store.snapshot();
    let err = in_tx!(fx.store, tx => allowlist::set(&fx.store, tx, vec!["919800000001@s.whatsapp.net".to_owned()]))
        .unwrap_err();
    assert_eq!(err, BookingPostError::BullionPinned);
    assert_eq!(err.code_num(), 2015);
    assert_eq!(fx.store.snapshot(), before);
}

#[tokio::test]
async fn booking_post_allowlist_keeping_bullion_jid_or_no_live_row_writes() {
    let fx = Fx::new();
    let (_, row) = fx.intent("k1").await;
    let keep = vec![BULLION_JID.to_owned(), "120363000000000002@g.us".to_owned()];
    in_tx!(fx.store, tx => allowlist::set(&fx.store, tx, keep.clone())).unwrap();
    assert_eq!(fx.store.snapshot().allowlist.last(), Some(&keep));

    fx.hand(row);
    fx.ack(row).await;
    in_tx!(fx.store, tx => allowlist::set(&fx.store, tx, Vec::new())).unwrap();
    assert_eq!(fx.store.snapshot().allowlist.last(), Some(&Vec::new()));
}
