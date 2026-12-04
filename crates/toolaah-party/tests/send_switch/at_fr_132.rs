//! AT-FR-132-a/b at unit level: a new client or supplier has no switch row, so `may_send` is false
//! (0 sends). The role lives only in the fixture; `SendSwitchCore` takes no role input
//! (07a-test-plan-annex AT-FR-132-a, AT-FR-132-b). The end-to-end runs are U3.25's.

use toolaah_ports::{Party, PartyCreate, PartyRole};
use toolaah_types::{LegalEntityId, Version};

use crate::{P1, block_on, core, reads};

/// A newly created party `P1` with only `role`.
fn new_party(role: PartyRole) -> Party {
    let mut body = PartyCreate::new("NEW", "New Party", LegalEntityId::new(10));
    body.roles = vec![role];
    Party::new(P1, Version::INITIAL, body)
}

/// Sends the switch allows for `party`: 1 if `may_send`, else 0.
fn sends(party: &Party) -> usize {
    usize::from(block_on(core(reads(None)).may_send(party.id)))
}

#[test]
fn send_switch_at_fr_132_a() {
    let party = new_party(PartyRole::Client);
    assert_eq!(party.roles, vec![PartyRole::Client]);
    assert_eq!(sends(&party), 0);
}

#[test]
fn send_switch_at_fr_132_b() {
    let party = new_party(PartyRole::Supplier);
    assert_eq!(party.roles, vec![PartyRole::Supplier]);
    assert_eq!(sends(&party), 0);
}
