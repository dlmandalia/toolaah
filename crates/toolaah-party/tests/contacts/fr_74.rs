//! FR-74: a party has 1..n WA numbers, `(party_id, number)` is unique, and a number may be shared
//! across parties with nothing merged (04-lld/06-delta-v032-data §1).

use toolaah_ports::ErrorCode;

use crate::{FakeStore, P1, P2, assert_err, block_on, core, ctx, new_contact};

#[test]
fn party_contact_unique_party_id_number_shared_ok() {
    let core = core(FakeStore::default());

    // USHA: two numbers for one party, each with its source msg id.
    let a = block_on(core.add(&ctx(), P1, new_contact("919800000001", "USHA", "msg-a"))).unwrap();
    let b = block_on(core.add(&ctx(), P1, new_contact("919800000002", "USHA", "msg-b"))).unwrap();
    assert_ne!(a.id, b.id);
    let rows = block_on(core.list(P1)).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].number, "919800000001");
    assert_eq!(rows[0].source_msg_id, "msg-a");
    assert_eq!(rows[1].number, "919800000002");
    assert_eq!(rows[1].source_msg_id, "msg-b");

    // Same number, same party: refused, nothing written.
    let err =
        block_on(core.add(&ctx(), P1, new_contact("919800000001", "USHA 2", "msg-c"))).unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some(("number", "taken")));
    let rows = block_on(core.list(P1)).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].nickname, "USHA");

    // NAKODA / dalaji: one number under two parties, each keeps its own row and nickname.
    let n1 =
        block_on(core.add(&ctx(), P1, new_contact("919811111111", "NAKODA", "msg-d"))).unwrap();
    let n2 =
        block_on(core.add(&ctx(), P2, new_contact("919811111111", "dalaji", "msg-e"))).unwrap();
    assert_ne!(n1.id, n2.id);
    assert_eq!(n1.party_id, P1);
    assert_eq!(n2.party_id, P2);
    let p1 = block_on(core.list(P1)).unwrap();
    let p2 = block_on(core.list(P2)).unwrap();
    assert_eq!(p1.len(), 3);
    assert_eq!(p2.len(), 1);
    assert!(
        p1.iter()
            .any(|c| c.number == "919811111111" && c.nickname == "NAKODA")
    );
    assert_eq!(p2[0].number, "919811111111");
    assert_eq!(p2[0].nickname, "dalaji");
    assert_eq!(p2[0].source_msg_id, "msg-e");
}

#[test]
fn contacts_add_trims_fields() {
    let core = core(FakeStore::default());
    let c = block_on(core.add(
        &ctx(),
        P1,
        new_contact(" 919800000001 ", " USHA ", " msg-a "),
    ))
    .unwrap();
    assert_eq!(c.number, "919800000001");
    assert_eq!(c.nickname, "USHA");
    assert_eq!(c.source_msg_id, "msg-a");
}

#[test]
fn contacts_add_stores_number_in_fr_74_normalized_form() {
    let core = core(FakeStore::default());
    let c = block_on(core.add(&ctx(), P1, new_contact("+919800000001", "USHA", "msg-a"))).unwrap();
    assert_eq!(c.number, "919800000001");
    let rows = block_on(core.list(P1)).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].number, "919800000001");
}

#[test]
fn contacts_add_duplicate_compares_normalized_numbers() {
    let core = core(FakeStore::default());
    block_on(core.add(&ctx(), P1, new_contact("919800000001", "USHA", "msg-a"))).unwrap();

    // `+`, spaces and hyphens normalise to the stored number, so each is the same contact.
    for raw in ["+919800000001", "+91 98000-00001", "91 (98000) 00001"] {
        let err = block_on(core.add(&ctx(), P1, new_contact(raw, "USHA 2", "msg-b"))).unwrap_err();
        assert_err(&err, ErrorCode::Validation, Some(("number", "taken")));
    }
    let rows = block_on(core.list(P1)).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].number, "919800000001");
    assert_eq!(rows[0].nickname, "USHA");

    // The same number under another party is still its own row (V14).
    let other = block_on(core.add(
        &ctx(),
        P2,
        new_contact("+91 98000-00001", "dalaji", "msg-c"),
    ))
    .unwrap();
    assert_eq!(other.number, "919800000001");
}

#[test]
fn contacts_set_nickname_and_remove() {
    let core = core(FakeStore::default());
    let c = block_on(core.add(&ctx(), P1, new_contact("919800000001", "USHA", "msg-a"))).unwrap();

    let renamed = block_on(core.set_nickname(&ctx(), P1, c.id, " Usha Ben ".to_owned())).unwrap();
    assert_eq!(renamed.nickname, "Usha Ben");
    assert_eq!(renamed.number, "919800000001");
    assert_eq!(block_on(core.list(P1)).unwrap()[0].nickname, "Usha Ben");

    // The contact belongs to P1, so P2 cannot see or change it.
    let err = block_on(core.set_nickname(&ctx(), P2, c.id, "x".to_owned())).unwrap_err();
    assert_err(&err, ErrorCode::NotFound, None);
    let err = block_on(core.remove(&ctx(), P2, c.id)).unwrap_err();
    assert_err(&err, ErrorCode::NotFound, None);

    block_on(core.remove(&ctx(), P1, c.id)).unwrap();
    assert!(block_on(core.list(P1)).unwrap().is_empty());
    let err = block_on(core.remove(&ctx(), P1, c.id)).unwrap_err();
    assert_err(&err, ErrorCode::NotFound, None);
}
