//! AT-FR-133-d: a gated row is handed only when the global gate is OPEN and the party switch is ON,
//! for clients and suppliers alike; rows held earlier stay held when both open (07a-test-plan-annex;
//! ADR-021; 04-lld/06-delta-v032-txn.md §2, §4).

use toolaah_outbox::handoff::{
    DestClass, Destination, GateState, HandoffOutcome, HandoffRow, HandoffState,
};

use crate::{DM, is_handed, oid, pid, rig, wa_row};

/// The client is reached on a WA DM, the supplier by email; both carry their `party_id`.
fn party_row(id: i64, supplier: bool, party: i64) -> HandoffRow {
    if supplier {
        let mut row = HandoffRow::new(
            oid(id),
            "vault_deliver",
            Destination::Email("desk@supplier.example".to_string()),
        );
        row.party_id = Some(pid(party));
        row
    } else {
        wa_row(id, DM, Some(party))
    }
}

#[tokio::test]
async fn at_fr_133_d() {
    for (supplier, party) in [(false, 21), (true, 22)] {
        let r = rig();
        let class = if supplier {
            DestClass::Email
        } else {
            DestClass::WaJid
        };

        // Party ON + gate CLOSED: 0 handed, held.
        r.store.set_switch(pid(party), true);
        r.store.set_gate(GateState::Closed, 1);
        r.store.seed_row(party_row(1, supplier, party));
        let out = r.run(1).await;
        assert!(matches!(out, HandoffOutcome::Held), "{supplier}: {out:?}");
        assert_eq!(r.row(1).state, HandoffState::HeldGated);
        assert_eq!(r.row(1).dest_class, Some(class));
        assert_eq!(r.ledger.count("outbox.held"), 1);
        assert_eq!(r.ledger.last_after("outbox.held")["reason"], "gate_closed");

        // Party OFF + gate OPEN: 0 handed, held.
        r.store.set_switch(pid(party), false);
        r.store.set_gate(GateState::Open, 2);
        r.store.seed_row(party_row(2, supplier, party));
        let out = r.run(2).await;
        assert!(matches!(out, HandoffOutcome::Held), "{supplier}: {out:?}");
        assert_eq!(r.row(2).state, HandoffState::HeldGated);
        assert_eq!(r.ledger.count("outbox.held"), 2);
        assert_eq!(r.ledger.last_after("outbox.held")["reason"], "switch_off");

        // Both open: only the new row is handed; the held rows stay held.
        r.store.set_switch(pid(party), true);
        r.store.seed_row(party_row(3, supplier, party));
        let out = r.run(3).await;
        let HandoffOutcome::Handed(row) = out else {
            panic!("{supplier}: new row not handed: {out:?}");
        };
        assert_eq!(row.outbox_id(), oid(3));
        assert_eq!(row.gate_version(), Some(2));
        assert_eq!(row.dest_class(), class);
        assert_eq!(r.row(3).state, HandoffState::Claimed);
        for held in [1, 2] {
            assert!(!is_handed(&r.run(held).await));
            assert_eq!(r.row(held).state, HandoffState::HeldGated);
        }
        assert_eq!(r.ledger.count("outbox.held"), 2);
    }
}
