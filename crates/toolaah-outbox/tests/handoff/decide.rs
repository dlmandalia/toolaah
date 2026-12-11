//! Classification, `dest_class`, the gate/switch decision, C-V14, the DO pack, the allowlist
//! reload and the relative lease (ADR-021; 04-lld/06-delta-v032-txn.md §2-4; -data.md §1, §3).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_outbox::handoff::{
    DestClass, Destination, GateState, GatedDeliver, GatedRow, HANDOFF_LEASE, HandoffOutcome,
    HandoffRow, HandoffState, NoHandoffReason,
};
use toolaah_ports::{Error, MockDb, MockTx, Tx};
use toolaah_types::OutboxId;

use crate::{DM, GROUP, at, clock, is_handed, oid, pid, rig, rig_with, store, wa_row};

#[tokio::test]
async fn dest_class_written_by_handoff() {
    let r = rig();
    // The producer claims `lks_group`, but the JID is not on the allowlist: the handoff writes
    // `wa_jid` and gates the row (held: the gate is CLOSED).
    let mut row = wa_row(1, DM, Some(5));
    row.dest_class = Some(DestClass::LksGroup);
    r.store.seed_row(row);
    r.store.set_switch(pid(5), true);
    assert!(matches!(r.run(1).await, HandoffOutcome::Held));
    assert_eq!(r.row(1).dest_class, Some(DestClass::WaJid));
    assert_eq!(r.row(1).state, HandoffState::HeldGated);
    assert_eq!(r.ledger.last_after("outbox.held")["dest_class"], "wa_jid");

    // The other way round: a producer `wa_jid` on an allowlisted group is written `lks_group`.
    let mut row = wa_row(2, GROUP, None);
    row.dest_class = Some(DestClass::WaJid);
    r.store.seed_row(row);
    let HandoffOutcome::Handed(handed) = r.run(2).await else {
        panic!("allowlisted group not handed");
    };
    assert_eq!(handed.dest_class(), DestClass::LksGroup);
    assert_eq!(r.row(2).dest_class, Some(DestClass::LksGroup));
}

#[tokio::test]
async fn held_gated_no_auto_send_on_open() {
    let r = rig();
    let mut row = wa_row(1, DM, Some(5));
    row.attempts = 3;
    r.store.seed_row(row);
    assert!(matches!(r.run(1).await, HandoffOutcome::Held));

    // Gate and switch open: nothing releases the held row, and a handoff on it is skipped.
    r.store.set_gate(GateState::Open, 2);
    r.store.set_switch(pid(5), true);
    assert!(matches!(r.run(1).await, HandoffOutcome::Skipped));
    assert_eq!(r.handoff.expire_held().await.unwrap(), 0);
    let held = r.row(1);
    assert_eq!(held.state, HandoffState::HeldGated);
    assert_eq!(held.attempts, 3);
    assert_eq!(held.claim_until, None);
    assert_eq!(held.gate_version, None);
    assert_eq!(r.ledger.events().len(), 1);
}

#[tokio::test]
async fn unknown_class_no_handoff() {
    let r = rig();
    r.store.set_gate(GateState::Open, 1);
    r.store.set_switch(pid(5), true);
    let mut cases = vec![
        // Unknown kind string.
        HandoffRow::new(oid(1), "fax", Destination::WaJid(DM.to_string())),
        // Internal kind carrying an external destination.
        HandoffRow::new(
            oid(2),
            "render",
            Destination::Email("a@b.example".to_string()),
        ),
        // External kind with no destination.
        HandoffRow::new(oid(3), "wa_reply", Destination::None),
    ];
    // A producer `dest_class` does not make an unknown row known.
    let mut producer = HandoffRow::new(oid(4), "fax", Destination::None);
    producer.dest_class = Some(DestClass::Internal);
    cases.push(producer);
    for mut row in cases {
        row.party_id = Some(pid(5));
        let id = row.id;
        let before = row.dest_class;
        r.store.seed_row(row);
        let out = r.handoff.handoff(id).await.unwrap();
        assert!(
            matches!(
                out,
                HandoffOutcome::NoHandoff(NoHandoffReason::DestClassUnknown)
            ),
            "{id:?}: {out:?}"
        );
        let after = r.store.row(id).unwrap();
        assert_eq!(after.state, HandoffState::New);
        assert_eq!(after.dest_class, before);
        assert_eq!(after.claim_until, None);
    }
    assert!(r.ledger.events().is_empty());
}

#[tokio::test]
async fn lks_and_internal_no_gate_read() {
    let r = rig();
    // Gate CLOSED: ungated rows are handed anyway, with no gate or switch read.
    r.store.seed_row(wa_row(1, GROUP, None));
    r.store
        .seed_row(HandoffRow::new(oid(2), "render", Destination::None));
    r.store
        .seed_row(HandoffRow::new(oid(3), "sheet_mirror", Destination::None));
    for (id, class) in [
        (1, DestClass::LksGroup),
        (2, DestClass::Internal),
        (3, DestClass::Internal),
    ] {
        r.store.clear_lock_log();
        let HandoffOutcome::Handed(row) = r.run(id).await else {
            panic!("row {id} not handed");
        };
        assert_eq!(row.dest_class(), class);
        assert_eq!(row.gate_version(), None);
        let stored = r.row(id);
        assert_eq!(stored.state, HandoffState::Claimed);
        assert_eq!(stored.dest_class, Some(class));
        assert_eq!(stored.gate_version, None);
        let log = r.store.lock_log();
        assert!(
            log.iter()
                .all(|e| e.table != "party_send_switch" && e.table != "setting"),
            "row {id}: {log:?}"
        );
    }
    assert!(r.ledger.events().is_empty());
}

#[tokio::test]
async fn cv14_shared_number_all_parties_on() {
    let r = rig();
    r.store.set_gate(GateState::Open, 3);
    r.store.set_number_parties(DM, &[pid(12), pid(11)]);
    r.store.set_switch(pid(11), true);
    r.store.set_switch(pid(12), false);

    // No party_id, one mapped party OFF: held.
    r.store.seed_row(wa_row(1, DM, None));
    assert!(matches!(r.run(1).await, HandoffOutcome::Held));
    let after = r.ledger.last_after("outbox.held");
    assert_eq!(after["reason"], "switch_off");
    assert!(after["party_id"].is_null());

    // Both ON: handed.
    r.store.set_switch(pid(12), true);
    r.store.seed_row(wa_row(2, DM, None));
    let HandoffOutcome::Handed(row) = r.run(2).await else {
        panic!("all parties ON not handed");
    };
    assert_eq!(row.gate_version(), Some(3));

    // A number mapped to no party, and an email with no party_id, fail closed.
    r.store
        .seed_row(wa_row(3, "919800000099@s.whatsapp.net", None));
    assert!(matches!(r.run(3).await, HandoffOutcome::Held));
    r.store.seed_row(HandoffRow::new(
        oid(4),
        "vault_deliver",
        Destination::Email("x@y.example".to_string()),
    ));
    assert!(matches!(r.run(4).await, HandoffOutcome::Held));
    r.store.seed_row(HandoffRow::new(
        oid(5),
        "vault_deliver",
        Destination::Vault("sftp".to_string()),
    ));
    assert!(matches!(r.run(5).await, HandoffOutcome::Held));
    assert_eq!(r.row(5).dest_class, Some(DestClass::Vault));
}

#[tokio::test]
async fn do_pack_needs_only_global_gate() {
    let r = rig();
    r.store.set_switch(pid(5), false);
    let mut row = wa_row(1, DM, Some(5));
    row.do_pack = true;
    r.store.seed_row(row.clone());

    // Gate CLOSED: held even for the DO pack.
    assert!(matches!(r.run(1).await, HandoffOutcome::Held));
    assert_eq!(r.ledger.last_after("outbox.held")["reason"], "gate_closed");

    // Gate OPEN, party OFF: the DO pack is handed.
    r.store.set_gate(GateState::Open, 2);
    row.id = oid(2);
    r.store.seed_row(row);
    let HandoffOutcome::Handed(handed) = r.run(2).await else {
        panic!("DO pack not handed");
    };
    assert_eq!(handed.gate_version(), Some(2));
}

#[tokio::test]
async fn gate_closed_wins_over_switch_off() {
    let r = rig();
    r.store.seed_row(wa_row(1, DM, Some(5)));
    assert!(matches!(r.run(1).await, HandoffOutcome::Held));
    let after = r.ledger.last_after("outbox.held");
    assert_eq!(after["reason"], "gate_closed");
    assert_eq!(after["state"], "HELD_GATED");
    assert_eq!(after["party_id"], 5);
    assert_eq!(after["dest_class"], "wa_jid");
    assert_eq!(after["held_at"], at(crate::MON_0000_IST).unix_micros());
    let ev = r.ledger.events().pop().unwrap();
    assert_eq!(ev.object_type, "outbox");
    assert_eq!(ev.object_id, "1");
    assert_eq!(ev.actor, "system");
    assert_eq!(ev.source, toolaah_ports::Source::System);
    assert_eq!(r.row(1).held_at, Some(at(crate::MON_0000_IST)));
}

#[tokio::test]
async fn allowlist_version_mismatch_reloads() {
    let r = rig();
    let jid = "120363000000000002@g.us";
    r.store.seed_row(wa_row(1, jid, None));
    assert!(matches!(r.run(1).await, HandoffOutcome::Held));
    assert_eq!(r.row(1).dest_class, Some(DestClass::WaJid));
    assert_eq!(r.store.allowlist_loads(), 1);

    // The allowlist gains the group and bumps its version: the next handoff reloads it.
    r.store.set_allowlist(&[GROUP, jid], 2);
    r.store.seed_row(wa_row(2, jid, None));
    let HandoffOutcome::Handed(row) = r.run(2).await else {
        panic!("reloaded allowlist not used");
    };
    assert_eq!(row.dest_class(), DestClass::LksGroup);
    assert_eq!(r.store.allowlist_loads(), 2);

    // Same version: the cached allowlist is used, no reload.
    r.store.seed_row(wa_row(3, GROUP, None));
    assert!(is_handed(&r.run(3).await));
    assert_eq!(r.store.allowlist_loads(), 2);
}

/// Consumer port fake: takes each `GatedRow` by value.
#[derive(Default)]
struct Deliverer {
    got: Mutex<Vec<(OutboxId, u64)>>,
}

#[async_trait]
impl GatedDeliver for Deliverer {
    async fn deliver(&self, row: GatedRow) -> Result<(), Error> {
        self.got
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((row.outbox_id(), row.lease_ms_left()));
        Ok(())
    }
}

#[tokio::test]
async fn lease_ms_left_relative_at_most_30s() {
    assert_eq!(HANDOFF_LEASE, Duration::from_secs(30));
    let r = rig();
    r.store.set_gate(GateState::Open, 4);
    r.store.set_switch(pid(5), true);
    r.store.seed_row(wa_row(1, DM, Some(5)));
    let HandoffOutcome::Handed(row) = r.run(1).await else {
        panic!("not handed");
    };
    assert_eq!(row.lease_ms_left(), 30_000);
    assert_eq!(row.gate_version(), Some(4));
    let until = r.row(1).claim_until.unwrap();
    assert_eq!(until, at(crate::MON_0000_IST + 30));
    let port = Deliverer::default();
    port.deliver(row).await.unwrap();
    assert_eq!(*port.got.lock().unwrap(), vec![(oid(1), 30_000)]);

    // 10 s pass between COMMIT and release: the lease left shrinks by 10 s.
    let store = store();
    store.set_gate(GateState::Open, 4);
    store.set_switch(pid(5), true);
    store.seed_row(wa_row(1, DM, Some(5)));
    let clock = clock();
    let slow = clock.clone();
    let mem = Arc::clone(&store);
    let mut db = MockDb::new();
    db.expect_tx().returning(move || {
        let slow = slow.clone();
        let mut inner = MockTx::new();
        inner.expect_commit().returning(move || {
            slow.advance(Duration::from_secs(10));
            Ok(())
        });
        let inner: Box<dyn Tx> = Box::new(inner);
        Ok(mem.begin(inner))
    });
    let r = rig_with(store, db, clock);
    let HandoffOutcome::Handed(row) = r.run(1).await else {
        panic!("not handed");
    };
    assert_eq!(row.lease_ms_left(), 20_000);
    assert_eq!(r.row(1).claim_until, Some(at(crate::MON_0000_IST + 30)));
}
