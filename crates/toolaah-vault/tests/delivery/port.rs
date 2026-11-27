//! `Delivery` behind the `toolaah_ports::VaultDelivery` port, through a test-only adapter.

use std::sync::Arc;

use async_trait::async_trait;
use toolaah_ports::{DeliveryMethod, Error, VaultDelivery, VaultPack, VaultReceipt};
use toolaah_vault::delivery::{Delivery, SendRequest};

use crate::{FakeLookup, FakeSender, Rig, block_on, docs, pack, vault};

/// The one-line delegation the integrator writes (W2, U2.06).
struct Adapter(Delivery<FakeLookup, FakeSender>);

#[async_trait]
impl VaultDelivery for Adapter {
    async fn deliver(&self, pack: VaultPack) -> Result<VaultReceipt, Error> {
        self.0.deliver(pack).await
    }
}

#[test]
fn delivery_implements_port_against_mock() {
    let cases = [
        (
            vault(1, Some("email"), Some("a@vault.example"), None),
            DeliveryMethod::Email,
            "a@vault.example",
        ),
        (
            vault(2, Some("whatsapp"), None, Some("chat-2")),
            DeliveryMethod::Whatsapp,
            "chat-2",
        ),
        (
            vault(
                3,
                Some("manual"),
                Some("unused@vault.example"),
                Some("group-3"),
            ),
            DeliveryMethod::Manual,
            "group-3",
        ),
    ];
    for (record, method, target) in cases {
        let id = record.id;
        let rig = Rig::new(FakeLookup::with(&[record]));
        let (email, whatsapp, manual) =
            (rig.email.clone(), rig.whatsapp.clone(), rig.manual.clone());
        let port: Arc<dyn VaultDelivery> = Arc::new(Adapter(rig.delivery));

        let first = block_on(port.deliver(pack(id.get(), &[7, 5, 7]))).expect("delivers");
        let second = block_on(port.deliver(pack(id.get(), &[7, 5, 7]))).expect("repeat delivers");
        assert_eq!(first.method, method);
        assert_eq!(first, second, "a repeat gives the same receipt");

        let expected = SendRequest {
            vault_id: id,
            target: target.to_owned(),
            docs: docs(&[7, 5, 7]),
        };
        let (own, others) = match method {
            DeliveryMethod::Email => (email, [whatsapp, manual]),
            DeliveryMethod::Whatsapp => (whatsapp, [email, manual]),
            _ => (manual, [email, whatsapp]),
        };
        assert_eq!(
            own.calls(),
            vec![expected.clone(), expected],
            "{method:?}: one call per deliver"
        );
        for other in others {
            assert!(
                other.calls().is_empty(),
                "{method:?}: other senders get nothing"
            );
        }
        assert_eq!(rig.lookup.calls(), vec![id, id]);
    }
}
