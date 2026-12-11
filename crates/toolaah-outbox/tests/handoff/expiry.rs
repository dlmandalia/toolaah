//! HELD_GATED option A expiry (FR-135, G17): a held row expires at the first `trading_day_end`
//! strictly after `held_at`, is logged and never sent (07a-test-plan-annex fake-clock rule;
//! 04-lld/06-delta-v032-txn.md §2 expire txn, §4).

use toolaah_outbox::handoff::{HandoffOutcome, HandoffState};
use toolaah_ports::ErrorCode;

use crate::{DAY, DM, MON_0000_IST, at, rig, wa_row};

const MIN: i64 = 60;

#[tokio::test]
async fn expire_held_at_trading_day_end() {
    let r = rig();
    // Held Mon 23:55 IST, attempts 2.
    r.clock.set(at(MON_0000_IST + DAY - 5 * MIN));
    let mut row = wa_row(1, DM, Some(5));
    row.attempts = 2;
    r.store.seed_row(row);
    assert!(matches!(r.run(1).await, HandoffOutcome::Held));
    // A NEW row is never touched by expiry.
    r.store.seed_row(wa_row(9, DM, Some(5)));

    // Mon 23:59:59 IST: still held.
    r.clock.set(at(MON_0000_IST + DAY - 1));
    assert_eq!(r.handoff.expire_held().await.unwrap(), 0);
    assert_eq!(r.row(1).state, HandoffState::HeldGated);
    assert_eq!(r.ledger.count("outbox.expired"), 0);

    // Tue 00:00:00 IST: expired, logged, no send, attempts unchanged.
    r.clock.set(at(MON_0000_IST + DAY));
    assert_eq!(r.handoff.expire_held().await.unwrap(), 1);
    let row = r.row(1);
    assert_eq!(row.state, HandoffState::HeldExpired);
    assert_eq!(row.attempts, 2);
    assert_eq!(row.claim_until, None);
    assert_eq!(r.ledger.count("outbox.expired"), 1);
    let after = r.ledger.last_after("outbox.expired");
    assert_eq!(after["state"], "HELD_EXPIRED");
    assert_eq!(after["trading_day_end"], "00:00");
    assert_eq!(
        after["held_at"],
        at(MON_0000_IST + DAY - 5 * MIN).unix_micros()
    );
    assert_eq!(r.row(9).state, HandoffState::New);

    // Expired rows stay expired: a second run and a handoff do nothing.
    assert_eq!(r.handoff.expire_held().await.unwrap(), 0);
    assert!(matches!(r.run(1).await, HandoffOutcome::Skipped));
    assert_eq!(r.ledger.count("outbox.expired"), 1);

    // Held at exactly Tue 00:00:00 IST: not expired until Wed 00:00:00 IST.
    r.store.seed_row(wa_row(2, DM, Some(5)));
    assert!(matches!(r.run(2).await, HandoffOutcome::Held));
    assert_eq!(r.handoff.expire_held().await.unwrap(), 0);
    r.clock.set(at(MON_0000_IST + 2 * DAY - 1));
    assert_eq!(r.handoff.expire_held().await.unwrap(), 0);
    r.clock.set(at(MON_0000_IST + 2 * DAY));
    assert_eq!(r.handoff.expire_held().await.unwrap(), 1);
    assert_eq!(r.row(2).state, HandoffState::HeldExpired);
}

#[tokio::test]
async fn expire_reads_trading_day_end_each_run() {
    let r = rig();
    // Held Mon 10:00 IST; the key says 18:30 IST.
    r.clock.set(at(MON_0000_IST + 10 * 60 * MIN));
    r.store.seed_row(wa_row(1, DM, Some(5)));
    assert!(matches!(r.run(1).await, HandoffOutcome::Held));
    r.store.set_trading_day_end("18:30");
    r.clock.set(at(MON_0000_IST + (18 * 60 + 29) * MIN));
    assert_eq!(r.handoff.expire_held().await.unwrap(), 0);
    r.clock.set(at(MON_0000_IST + (18 * 60 + 30) * MIN));
    assert_eq!(r.handoff.expire_held().await.unwrap(), 1);
    assert_eq!(
        r.ledger.last_after("outbox.expired")["trading_day_end"],
        "18:30"
    );
}

#[tokio::test]
async fn malformed_trading_day_end_expires_nothing() {
    let r = rig();
    r.store.seed_row(wa_row(1, DM, Some(5)));
    assert!(matches!(r.run(1).await, HandoffOutcome::Held));
    r.clock.set(at(MON_0000_IST + 3 * DAY));
    for bad in [
        "", "24:00", "23:60", "7:00", "07:5", "0700", "07-00", "ab:cd", "07:00 ",
    ] {
        r.store.set_trading_day_end(bad);
        let err = r.handoff.expire_held().await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation, "{bad:?}");
        assert_eq!(r.row(1).state, HandoffState::HeldGated, "{bad:?}");
    }
    assert_eq!(r.ledger.count("outbox.expired"), 0);
}
