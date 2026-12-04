//! Option A (04-lld/06-delta-v032-txn.md §4): opening the gate and switch releases no held row; only
//! a fresh `NEW` row is handed.

use toolaah_outbox::handoff::{GateState, HandoffState};

use crate::{DM, Pull, oid, pid, rig, wa_row};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gate_open_no_bulk_release() {
    let r = rig();
    r.store.set_switch(pid(5), false);
    let held = 1..=5;
    for id in held.clone() {
        let mut row = wa_row(id, DM, Some(5));
        row.attempts = 2;
        r.store.seed_row(row);
        assert_eq!(r.pull(id).await, Pull::Held);
    }

    r.store.set_gate(GateState::Open, 2);
    r.store.set_switch(pid(5), true);
    for id in held.clone() {
        assert_eq!(r.pull(id).await, Pull::Skipped);
    }
    for id in held {
        let row = r.row(id);
        assert_eq!(row.state, HandoffState::HeldGated);
        assert_eq!(row.attempts, 2);
    }
    assert_eq!(r.consumer.count(), 0);

    r.store.seed_row(wa_row(99, DM, Some(5)));
    assert_eq!(r.pull(99).await, Pull::Handed);
    assert_eq!(r.consumer.delivered(), vec![(oid(99), Some(2))]);
}
