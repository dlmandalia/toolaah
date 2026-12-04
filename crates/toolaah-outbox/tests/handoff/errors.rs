//! Fail closed (V13): a gate-read error, 3001 at BEGIN and 3006 on COMMIT hand nothing and leave
//! the row NEW (04-lld/06-delta-v032-txn.md §2, §4 table; 04-lld/00-error-codes §2).

use std::sync::Arc;

use toolaah_outbox::handoff::{GateState, HandoffState};
use toolaah_ports::{Error, ErrorCode, MockDb, MockTx, Tx};

use crate::{DM, clock, oid, pid, rig, rig_with, store, wa_row};

#[tokio::test]
async fn gate_read_error_leaves_row_new() {
    let r = rig();
    r.store.set_gate(GateState::Open, 2);
    r.store.set_switch(pid(5), true);
    r.store.seed_row(wa_row(1, DM, Some(5)));
    r.store.fail_gate_read(true);
    let err = r.handoff.handoff(oid(1)).await.unwrap_err();
    assert_ne!(err.code, ErrorCode::Held);
    let row = r.row(1);
    assert_eq!(row.state, HandoffState::New);
    assert_eq!(row.dest_class, None);
    assert_eq!(row.held_at, None);
    assert!(r.ledger.events().is_empty());

    // Same with the gate CLOSED: a failed read never holds.
    r.store.set_gate(GateState::Closed, 3);
    assert!(r.handoff.handoff(oid(1)).await.is_err());
    assert_eq!(r.row(1).state, HandoffState::New);

    // The read recovers: the row is retried and handed.
    r.store.fail_gate_read(false);
    r.store.set_gate(GateState::Open, 4);
    assert!(crate::is_handed(&r.run(1).await));
}

#[tokio::test]
async fn quorum_lost_at_begin_hands_nothing() {
    let store = store();
    store.set_gate(GateState::Open, 2);
    store.set_switch(pid(5), true);
    store.seed_row(wa_row(1, DM, Some(5)));
    let mut db = MockDb::new();
    db.expect_tx()
        .returning(|| Err(Error::new(ErrorCode::QuorumLost, "no standby")));
    let r = rig_with(store, db, clock());
    let err = r.handoff.handoff(oid(1)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::QuorumLost);
    assert_eq!(r.row(1).state, HandoffState::New);
    assert!(r.store.lock_log().is_empty());
}

#[tokio::test]
async fn held_on_commit_hands_nothing() {
    let store = store();
    store.set_gate(GateState::Open, 2);
    store.set_switch(pid(5), true);
    store.seed_row(wa_row(1, DM, Some(5)));
    store.seed_row(wa_row(2, DM, Some(6)));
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

    // A row that would be handed: 3006, not CLAIMED, no GatedRow.
    let err = r.handoff.handoff(oid(1)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Held);
    let row = r.row(1);
    assert_eq!(row.state, HandoffState::New);
    assert_eq!(row.claim_until, None);
    assert_eq!(row.gate_version, None);
    assert_eq!(row.dest_class, None);

    // A row that would be held: 3006 and the hold is not published either.
    let err = r.handoff.handoff(oid(2)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Held);
    assert_eq!(r.row(2).state, HandoffState::New);
    assert_eq!(r.row(2).held_at, None);
}
