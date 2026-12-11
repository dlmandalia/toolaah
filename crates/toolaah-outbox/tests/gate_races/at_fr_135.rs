//! AT-FR-135-a/b (07a-test-plan-annex lines 69-70; 04-lld/06-delta-v032-txn.md §2 expire txn, §4
//! option A): a row held on Monday IST with `trading_day_end` `00:00` is still held at 23:59:59 and
//! expires at Tue 00:00:00, logged and never sent, for a client and a supplier party.

use toolaah_outbox::handoff::{GateState, HandoffState};

use crate::{DAY, DM, HOUR, MON_0000_IST, Pull, Rig, at, pid, rig, wa_row};

/// Client party id.
const CLIENT: i64 = 5;
/// Supplier party id (FR-132 switches cover suppliers too).
const SUPPLIER: i64 = 7;

/// A rig with row 1 for `party` held at Mon 10:00 IST (gate CLOSED, switch ON).
async fn held_monday(party: i64) -> Rig {
    let r = rig();
    r.store.set_trading_day_end("00:00");
    r.store.set_switch(pid(party), true);
    r.clock.set(at(MON_0000_IST + 10 * HOUR));
    r.store.seed_row(wa_row(1, DM, Some(party)));
    assert_eq!(r.pull(1).await, Pull::Held);
    assert_eq!(r.row(1).state, HandoffState::HeldGated);
    r
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_fr_135_a() {
    for (who, party) in [("client", CLIENT), ("supplier", SUPPLIER)] {
        let r = held_monday(party).await;
        // Mon 23:59:59 IST: not yet the day end.
        r.clock.set(at(MON_0000_IST + DAY - 1));
        assert_eq!(r.handoff.expire_held().await.unwrap(), 0, "{who}");
        assert_eq!(r.row(1).state, HandoffState::HeldGated, "{who}");
        assert_eq!(r.ledger.count("outbox.expired"), 0, "{who}");
        assert_eq!(r.consumer.count(), 0, "{who}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_fr_135_b() {
    for (who, party) in [("client", CLIENT), ("supplier", SUPPLIER)] {
        let r = held_monday(party).await;
        // Tue 00:00:00 IST: expired with one FR-2 `outbox.expired` event, no send.
        r.clock.set(at(MON_0000_IST + DAY));
        assert_eq!(r.handoff.expire_held().await.unwrap(), 1, "{who}");
        assert_eq!(r.row(1).state, HandoffState::HeldExpired, "{who}");
        assert_eq!(r.ledger.count("outbox.expired"), 1, "{who}");
        assert_eq!(r.ledger.count_for("outbox.expired", 1), 1, "{who}");
        assert_eq!(r.consumer.count(), 0, "{who}");

        // Gate and switch open: the expired row is never handed.
        r.store.set_gate(GateState::Open, 2);
        r.store.set_switch(pid(party), true);
        assert_eq!(r.pull(1).await, Pull::Skipped, "{who}");
        assert_eq!(r.row(1).state, HandoffState::HeldExpired, "{who}");
        assert_eq!(r.ledger.count("outbox.expired"), 1, "{who}");
        assert_eq!(r.consumer.count(), 0, "{who}");
    }
}
