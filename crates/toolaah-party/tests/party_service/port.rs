//! `create`, `edit` and `add_gst_co` happy paths with the `PartyService` port types (03-hld-modules §2 M05).

use std::sync::{Arc, Mutex};

use toolaah_party::party_service::{CondWrite, PartyRecord};
use toolaah_ports::{Error, Party, PartyCreate, PartyPatch, PartyRole, Source, WriteCtx};
use toolaah_types::{LegalEntityId, PartyId, Version};

use crate::{LE_LINK, LE_OWN, MockStore, P1, block_on, core};

#[test]
fn party_service_implements_port_against_mock() {
    let ctx = WriteCtx::new(Source::Ui, "ui");
    // The mock keeps the stored row so each step reads what the previous one wrote.
    let row: Arc<Mutex<Option<PartyRecord>>> = Arc::new(Mutex::new(None));

    let mut store = MockStore::new();
    store
        .expect_legal_entity_exists()
        .returning(|id: LegalEntityId| Ok(id == LE_OWN || id == LE_LINK));
    store.expect_code_in_use().returning(|_, _| Ok(false));
    let r = Arc::clone(&row);
    store
        .expect_get_party()
        .returning(move |_| Ok(r.lock().unwrap().clone()));
    let r = Arc::clone(&row);
    store
        .expect_insert_party()
        .times(1)
        .returning(move |body: PartyCreate| {
            *r.lock().unwrap() = Some(PartyRecord {
                party: Party::new(P1, Version::INITIAL, body),
                gst_cos: Vec::new(),
            });
            Ok(P1)
        });
    let r = Arc::clone(&row);
    store
        .expect_update_party()
        .times(1)
        .returning(move |expected: Version, party: Party| {
            let mut guard = r.lock().unwrap();
            let rec = guard.as_mut().unwrap();
            assert_eq!(rec.party.version, expected);
            rec.party = party;
            Ok(CondWrite::Applied)
        });
    let r = Arc::clone(&row);
    store.expect_insert_gst_co().times(1).returning(
        move |id: PartyId, expected: Version, next: Version, le: LegalEntityId| {
            let mut guard = r.lock().unwrap();
            let rec = guard.as_mut().unwrap();
            assert_eq!(id, P1);
            assert_eq!(rec.party.version, expected);
            rec.party.version = next;
            rec.gst_cos.push(le);
            Ok(CondWrite::Applied)
        },
    );
    let svc = core(store);

    let mut body = PartyCreate::new("ACME", "Acme Bullion", LE_OWN);
    body.tds_rate_bp = Some(10);
    body.roles = vec![PartyRole::Client];
    let created: Result<Party, Error> = block_on(svc.create(&ctx, body));
    let created = created.unwrap();
    assert_eq!(created.id, P1);
    assert_eq!(created.version, Version::INITIAL);
    assert_eq!(created.legal_entity_id, LE_OWN);
    assert_eq!(created.roles, vec![PartyRole::Client]);
    assert_eq!(created.tds_rate_bp, Some(10));

    let mut patch = PartyPatch::default();
    patch.display_name = Some("Acme Bullion Pvt".into());
    let edited: Result<Party, Error> = block_on(svc.edit(&ctx, P1, created.version, patch));
    let edited = edited.unwrap();
    assert_eq!(edited.version, Version::new(2));
    assert_eq!(edited.display_name, "Acme Bullion Pvt");
    // Fields not in the patch are unchanged.
    assert_eq!(edited.code, "ACME");
    assert_eq!(edited.legal_entity_id, LE_OWN);
    assert_eq!(edited.tds_rate_bp, Some(10));
    assert_eq!(edited.roles, vec![PartyRole::Client]);

    let linked: Result<Party, Error> = block_on(svc.add_gst_co(&ctx, P1, edited.version, LE_LINK));
    let linked = linked.unwrap();
    assert_eq!(linked.version, Version::new(3));
    assert_eq!(linked.display_name, "Acme Bullion Pvt");
    assert_eq!(linked.legal_entity_id, LE_OWN);

    // After the link the party has two GST companies, so a trade must pick one.
    assert_eq!(block_on(svc.trade_gst_co(P1, Some(LE_LINK))), Ok(LE_LINK));
}
