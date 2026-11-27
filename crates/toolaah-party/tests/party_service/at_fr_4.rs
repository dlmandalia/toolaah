//! AT-FR-4-a: every WA-group and UI user is a master; no role or field rules (02-prd FR-4).

use toolaah_party::party_service::CondWrite;
use toolaah_ports::{PartyPatch, PartyRole, Source, WriteCtx};
use toolaah_types::{LegalEntityId, Version};

use crate::{LE_OTHER, MockStore, P1, block_on, core, record};

fn patch_all() -> PartyPatch {
    let mut patch = PartyPatch::default();
    patch.code = Some("ACME2".into());
    patch.display_name = Some("Acme Two".into());
    patch.legal_entity_id = Some(LE_OTHER);
    patch.tds_rate_bp = Some(0);
    patch.roles = Some(vec![PartyRole::Client, PartyRole::Supplier]);
    patch
}

#[test]
fn party_service_at_fr_4_a() {
    for ctx in [
        WriteCtx::new(Source::Wa, "919876543210"),
        WriteCtx::new(Source::Ui, "ui"),
    ] {
        let mut store = MockStore::new();
        store
            .expect_get_party()
            .returning(|_| Ok(Some(record(Version::INITIAL, &[]))));
        store
            .expect_legal_entity_exists()
            .returning(|id: LegalEntityId| Ok(id == LE_OTHER));
        store.expect_code_in_use().returning(|_, _| Ok(false));
        store
            .expect_update_party()
            .times(1)
            .returning(|_, _| Ok(CondWrite::Applied));
        let got = block_on(core(store).edit(&ctx, P1, Version::INITIAL, patch_all()))
            .unwrap_or_else(|e| panic!("{ctx:?}: {e:?}"));
        assert_eq!(got.code, "ACME2");
        assert_eq!(got.display_name, "Acme Two");
        assert_eq!(got.legal_entity_id, LE_OTHER);
        assert_eq!(got.tds_rate_bp, Some(0));
        assert_eq!(got.roles, vec![PartyRole::Client, PartyRole::Supplier]);
        assert_eq!(got.version, Version::new(2));
    }
}
