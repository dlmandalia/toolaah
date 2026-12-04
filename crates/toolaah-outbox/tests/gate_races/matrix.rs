//! The txn §4 state x event matrix (04-lld/06-delta-v032-txn.md §2, §4): each case asserts the
//! final row state and the number of `GatedRow`s delivered.

use std::sync::Arc;
use std::time::Duration;

use toolaah_outbox::handoff::{
    DestClass, Destination, GateState, HANDOFF_LEASE, HandoffRow, HandoffState,
};
use toolaah_ports::{Error, ErrorCode, MockDb, MockTx, Tx};

use crate::{DM, GROUP, Pull, RecConsumer, clock, oid, pid, rig, rig_with, store, wa_row};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn close_vs_handoff() {
    let r = rig();
    r.store.set_gate(GateState::Open, 2);
    r.store.set_switch(pid(5), true);
    for id in 1..=3 {
        r.store.seed_row(wa_row(id, DM, Some(5)));
    }
    // Handed and committed while OPEN.
    assert_eq!(r.pull(1).await, Pull::Handed);
    assert_eq!(r.consumer.count(), 1);

    // Close txn stand-in: CLOSED with `gate_version` bumped.
    r.store.set_gate(GateState::Closed, 3);
    assert_eq!(r.pull(2).await, Pull::Held);
    assert_eq!(r.pull(3).await, Pull::Held);
    assert_eq!(r.pull(1).await, Pull::Skipped);
    assert_eq!(r.row(2).state, HandoffState::HeldGated);
    assert_eq!(r.row(3).state, HandoffState::HeldGated);

    // Zero after close; the row handed before it keeps the old version.
    assert_eq!(r.consumer.count(), 1);
    assert_eq!(r.consumer.delivered(), vec![(oid(1), Some(2))]);
    assert_eq!(r.row(1).state, HandoffState::Claimed);
    assert_eq!(r.row(1).gate_version, Some(2));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_after_close_no_local_replay() {
    let r = rig();
    r.store.set_gate(GateState::Open, 2);
    r.store.set_switch(pid(5), true);
    r.store.seed_row(wa_row(1, DM, Some(5)));
    assert_eq!(r.pull(1).await, Pull::Handed);
    r.store.set_gate(GateState::Closed, 3);

    // The restarted consumer has no in-memory rows; it can only re-fetch through the choke.
    let restarted = RecConsumer::default();
    assert_eq!(r.try_pull_to(&restarted, 1).await.unwrap(), Pull::Skipped);
    // Even after lease expiry and takeover the re-fetch is re-checked and held.
    r.clock.advance(HANDOFF_LEASE + Duration::from_secs(1));
    r.take_over(1);
    assert_eq!(r.try_pull_to(&restarted, 1).await.unwrap(), Pull::Held);

    assert_eq!(restarted.count(), 0);
    assert_eq!(r.consumer.count() + restarted.count(), 1);
    assert_eq!(r.row(1).state, HandoffState::HeldGated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn smtp_do_pack_gate_closed_held() {
    let r = rig();
    let mut row = HandoffRow::new(
        oid(1),
        "holding",
        Destination::Email("desk@party.example".to_string()),
    );
    row.party_id = Some(pid(5));
    row.do_pack = true;
    r.store.seed_row(row.clone());

    // DO pack, party ON, global CLOSED: held.
    r.store.set_switch(pid(5), true);
    assert_eq!(r.pull(1).await, Pull::Held);
    assert_eq!(r.row(1).state, HandoffState::HeldGated);
    assert_eq!(r.row(1).dest_class, Some(DestClass::Email));
    assert_eq!(r.consumer.count(), 0);

    // Same row, global OPEN, party OFF: the DO pack needs FR-133 only, so it is handed.
    r.store.seed_row(row);
    r.store.set_gate(GateState::Open, 2);
    r.store.set_switch(pid(5), false);
    assert_eq!(r.pull(1).await, Pull::Handed);
    assert_eq!(r.row(1).state, HandoffState::Claimed);
    assert_eq!(r.consumer.delivered(), vec![(oid(1), Some(2))]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn party_dm_reply_gated() {
    let r = rig();
    r.store.set_gate(GateState::Open, 2);
    r.store.set_switch(pid(5), false);
    r.store.seed_row(wa_row(1, DM, Some(5)));
    assert_eq!(r.pull(1).await, Pull::Held);
    assert_eq!(r.row(1).dest_class, Some(DestClass::WaJid));
    assert_eq!(r.row(1).state, HandoffState::HeldGated);
    assert_eq!(r.consumer.count(), 0);

    // An allowlisted LKS group, same kind and party: handed with no switch or gate read.
    r.store.seed_row(wa_row(2, GROUP, Some(5)));
    r.store.clear_lock_log();
    assert_eq!(r.pull(2).await, Pull::Handed);
    assert_eq!(r.row(2).dest_class, Some(DestClass::LksGroup));
    let log = r.store.lock_log();
    assert!(
        log.iter()
            .all(|e| e.table != "party_send_switch" && e.table != "setting"),
        "{log:?}"
    );
    assert_eq!(r.consumer.delivered(), vec![(oid(2), None)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gate_read_error_stays_new() {
    let r = rig();
    r.store.set_gate(GateState::Open, 2);
    r.store.set_switch(pid(5), true);
    r.store.seed_row(wa_row(1, DM, Some(5)));
    r.store.fail_gate_read(true);
    assert!(r.try_pull(1).await.is_err());
    let row = r.row(1);
    assert_eq!(row.state, HandoffState::New);
    assert_eq!(row.held_at, None);
    assert!(r.ledger.events().is_empty());
    assert_eq!(r.consumer.count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quorum_lost_at_begin_nothing_handed() {
    let store = store();
    store.set_gate(GateState::Open, 2);
    store.set_switch(pid(5), true);
    store.seed_row(wa_row(1, DM, Some(5)));
    let mut db = MockDb::new();
    db.expect_tx()
        .returning(|| Err(Error::new(ErrorCode::QuorumLost, "no standby")));
    let r = rig_with(store, db, clock());
    let err = r.try_pull(1).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::QuorumLost);
    assert_eq!(r.row(1).state, HandoffState::New);
    assert!(r.ledger.events().is_empty());
    assert_eq!(r.consumer.count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn held_on_commit_nothing_handed() {
    let store = store();
    store.set_gate(GateState::Open, 2);
    store.set_switch(pid(5), true);
    store.seed_row(wa_row(1, DM, Some(5)));
    let mem = Arc::clone(&store);
    let mut db = MockDb::new();
    db.expect_tx().returning(move || {
        let mut inner = MockTx::new();
        inner
            .expect_commit()
            .returning(|| Err(Error::new(ErrorCode::Held, "commit outcome unknown")));
        let inner: Box<dyn Tx> = Box::new(inner);
        Ok(mem.begin(inner))
    });
    let r = rig_with(store, db, clock());
    let err = r.try_pull(1).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Held);
    let row = r.row(1);
    assert_ne!(row.state, HandoffState::Claimed);
    assert_eq!(row.state, HandoffState::New);
    assert_eq!(row.claim_until, None);
    assert_eq!(r.consumer.count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lease_expiry_rechecks_new_gate_version() {
    let r = rig();
    r.store.set_gate(GateState::Open, 1);
    r.store.set_switch(pid(5), true);
    r.store.seed_row(wa_row(1, DM, Some(5)));
    assert_eq!(r.pull(1).await, Pull::Handed);
    assert_eq!(r.consumer.delivered(), vec![(oid(1), Some(1))]);

    // Lease runs out, the gate closes (v2) and the row is taken over back to NEW.
    r.clock.advance(HANDOFF_LEASE + Duration::from_secs(1));
    r.store.set_gate(GateState::Closed, 2);
    r.take_over(1);
    let before = r.consumer.count();
    assert_eq!(r.pull(1).await, Pull::Held);

    // Nothing was produced after the advance, so nothing at v1 either.
    assert_eq!(r.consumer.count(), before);
    assert_eq!(
        r.consumer.delivered()[before..]
            .iter()
            .filter(|(_, v)| *v == Some(1))
            .count(),
        0
    );
    assert_eq!(r.row(1).state, HandoffState::HeldGated);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn switch_off_mid_fan_out() {
    let r = rig();
    r.store.set_gate(GateState::Open, 2);
    r.store.set_switch(pid(5), true);
    r.store.set_switch(pid(6), true);
    for id in 1..=6 {
        r.store.seed_row(wa_row(id, DM, Some(5)));
    }
    for id in 11..=13 {
        r.store
            .seed_row(wa_row(id, "919800000002@s.whatsapp.net", Some(6)));
    }
    let k = 3;
    for id in 1..=k {
        assert_eq!(r.pull(id).await, Pull::Handed);
    }
    r.store.set_switch(pid(5), false);
    for id in k + 1..=6 {
        assert_eq!(r.pull(id).await, Pull::Held);
        assert_eq!(r.row(id).state, HandoffState::HeldGated);
    }
    let party5 = |d: &[(toolaah_types::OutboxId, Option<i32>)]| {
        d.iter().filter(|(id, _)| id.get() <= 6).count()
    };
    assert_eq!(party5(&r.consumer.delivered()), 3);

    // The other party is still ON.
    for id in 11..=13 {
        assert_eq!(r.pull(id).await, Pull::Handed);
    }
    assert_eq!(party5(&r.consumer.delivered()), 3);
    assert_eq!(r.consumer.count(), 6);
}
