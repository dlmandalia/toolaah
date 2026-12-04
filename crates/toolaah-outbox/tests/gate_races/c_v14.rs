//! C-V14 shared number (04-lld/06-delta-v032-txn.md §3): a DM reply with no `party_id` from a number
//! mapped to more than one party is handed only when every mapped party is ON.

use toolaah_outbox::handoff::{GateState, HandoffState};

use crate::{DM, Pull, oid, pid, rig, wa_row};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn c_v14_shared_number_one_party_off_held() {
    let r = rig();
    r.store.set_number_parties(DM, &[pid(6), pid(5)]);
    r.store.set_gate(GateState::Open, 2);
    r.store.set_switch(pid(5), true);
    r.store.set_switch(pid(6), false);

    // One mapped party OFF: held, and both switches were read.
    r.store.seed_row(wa_row(1, DM, None));
    r.store.clear_lock_log();
    assert_eq!(r.pull(1).await, Pull::Held);
    assert_eq!(r.row(1).state, HandoffState::HeldGated);
    let switches: Vec<String> = r
        .store
        .lock_log()
        .into_iter()
        .filter(|e| e.table == "party_send_switch")
        .map(|e| e.row)
        .collect();
    assert_eq!(switches, vec!["5".to_string(), "6".to_string()]);
    assert_eq!(r.consumer.count(), 0);

    // Both ON: a fresh row is handed; the held one stays held (no auto-release).
    r.store.set_switch(pid(6), true);
    r.store.seed_row(wa_row(2, DM, None));
    assert_eq!(r.pull(2).await, Pull::Handed);
    assert_eq!(r.row(1).state, HandoffState::HeldGated);
    assert_eq!(r.consumer.delivered(), vec![(oid(2), Some(2))]);
}
