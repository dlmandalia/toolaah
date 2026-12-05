//! Startup guard check (-data.md §2, §4): `pg_trigger.tgenabled = 'O'` for all nine triggers.

use toolaah_outbox::booking_post::{check_guards, BookingPostError, GUARD_TRIGGERS};

use super::Fx;

#[tokio::test]
async fn booking_post_startup_all_triggers_enabled_is_ok() {
    let fx = Fx::new();
    assert_eq!(GUARD_TRIGGERS.len(), 9);
    check_guards(&fx.store).await.unwrap();
}

#[tokio::test]
async fn booking_post_startup_disabled_trigger_is_guard_2017() {
    let fx = Fx::new();
    fx.store.edit(|d| {
        let t = d
            .triggers
            .iter_mut()
            .find(|(n, _)| n == "trg_bp_transition")
            .unwrap();
        t.1 = 'D';
    });
    let err = check_guards(&fx.store).await.unwrap_err();
    assert_eq!(err, BookingPostError::Guard("trg_bp_transition"));
    assert_eq!(err.code_num(), 2017);
}

#[tokio::test]
async fn booking_post_startup_missing_trigger_is_guard_2017() {
    let fx = Fx::new();
    fx.store
        .edit(|d| d.triggers.retain(|(n, _)| n != "trg_outbox_bp_no_requeue"));
    let err = check_guards(&fx.store).await.unwrap_err();
    assert_eq!(err, BookingPostError::Guard("trg_outbox_bp_no_requeue"));
    assert_eq!(err.code_num(), 2017);
}
