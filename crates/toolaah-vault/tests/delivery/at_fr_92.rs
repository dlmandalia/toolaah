//! AT-FR-92-a: two vaults, each gets the pack by its own method; no vault login (FR-92, FR-122).

use toolaah_ports::DeliveryMethod;
use toolaah_types::VaultId;
use toolaah_vault::delivery::SendRequest;

use crate::{FakeLookup, Rig, block_on, docs, pack, vault};

#[test]
fn delivery_at_fr_92_a_each_vault_own_method() {
    let a = vault(1, Some("email"), Some("ops@vault-a.example"), None);
    let b = vault(2, Some("whatsapp"), None, Some("chat-b"));
    let rig = Rig::new(FakeLookup::with(&[a, b]));

    let receipt = block_on(rig.delivery.deliver(pack(1, &[30, 10, 20]))).expect("vault A delivers");
    assert_eq!(receipt.method, DeliveryMethod::Email);
    assert_eq!(
        rig.email.calls(),
        vec![SendRequest {
            vault_id: VaultId::new(1),
            target: "ops@vault-a.example".to_owned(),
            docs: docs(&[30, 10, 20]),
        }]
    );
    assert!(
        rig.whatsapp.calls().is_empty(),
        "A's pack must not reach whatsapp"
    );
    assert!(
        rig.manual.calls().is_empty(),
        "A's pack must not reach manual"
    );

    let receipt = block_on(rig.delivery.deliver(pack(2, &[40, 41]))).expect("vault B delivers");
    assert_eq!(receipt.method, DeliveryMethod::Whatsapp);
    assert_eq!(
        rig.whatsapp.calls(),
        vec![SendRequest {
            vault_id: VaultId::new(2),
            target: "chat-b".to_owned(),
            docs: docs(&[40, 41]),
        }]
    );
    assert_eq!(rig.email.calls().len(), 1, "B's pack must not reach email");
    assert!(
        rig.manual.calls().is_empty(),
        "B's pack must not reach manual"
    );

    for call in rig.email.calls() {
        assert_ne!(call.vault_id, VaultId::new(2));
        assert_ne!(call.target, "chat-b");
    }
    for call in rig.whatsapp.calls() {
        assert_ne!(call.vault_id, VaultId::new(1));
        assert_ne!(call.target, "ops@vault-a.example");
    }
    assert_eq!(rig.lookup.calls(), vec![VaultId::new(1), VaultId::new(2)]);
}
