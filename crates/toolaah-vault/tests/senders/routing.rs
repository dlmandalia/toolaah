//! The real `VaultSender` type fills all three `Delivery` slots; each vault reaches only its own
//! sender. No sender does anything before `send` (the gate is the caller's, in M21).

use serde_json::json;
use toolaah_ports::{DeliveryMethod, Error, VaultPack};
use toolaah_types::VaultId;
use toolaah_vault::delivery::{Delivery, MethodCfg, VaultLookup, VaultRecord};
use toolaah_vault::senders::VaultSender;

use crate::{FakeMail, FakeStore, block_on, docs, payload};

/// Vault table with one active vault per method.
pub struct Vaults(pub Vec<VaultRecord>);

impl VaultLookup for Vaults {
    async fn vault(&self, id: VaultId) -> Result<Option<VaultRecord>, Error> {
        Ok(self.0.iter().find(|v| v.id == id).cloned())
    }
}

pub fn vault(id: i64, method: &str, to: Option<&str>, chat: Option<&str>) -> VaultRecord {
    VaultRecord {
        id: VaultId::new(id),
        active: true,
        delivery_method: Some(method.to_owned()),
        method_cfg: MethodCfg {
            to: to.map(str::to_owned),
            chat: chat.map(str::to_owned),
        },
    }
}

pub fn vaults() -> Vaults {
    Vaults(vec![
        vault(1, "email", Some("desk@vault.example"), None),
        vault(2, "whatsapp", None, Some("wa-chat@s.whatsapp.net")),
        vault(3, "manual", None, Some("lks-group@g.us")),
    ])
}

/// A delivery wired with three real senders over separate fakes.
pub struct Rig {
    pub delivery: Delivery<Vaults, VaultSender<FakeMail>>,
    pub mail: FakeMail,
    pub wa: FakeStore,
    pub manual: FakeStore,
}

impl Rig {
    pub fn new(mail: FakeMail, wa: FakeStore, manual: FakeStore) -> Rig {
        Rig {
            delivery: Delivery::new(
                vaults(),
                VaultSender::email(mail.clone()),
                wa.whatsapp(),
                manual.manual(),
            ),
            mail,
            wa,
            manual,
        }
    }

    pub fn ok() -> Rig {
        Rig::new(FakeMail::new(), FakeStore::new(), FakeStore::new())
    }
}

#[test]
fn nothing_happens_before_send() {
    let rig = Rig::ok();
    assert!(rig.mail.calls().is_empty());
    for store in [&rig.wa, &rig.manual] {
        let log = store.log();
        assert_eq!(log.txs, 0);
        assert!(log.enqueues.is_empty());
        assert_eq!(log.commits, 0);
    }
}

#[test]
fn delivery_routes_each_vault_to_its_own_sender() -> Result<(), Error> {
    let rig = Rig::ok();

    let receipt = block_on(
        rig.delivery
            .deliver(VaultPack::new(VaultId::new(1), docs(&[11, 12]))),
    )?;
    assert_eq!(receipt.method, DeliveryMethod::Email);
    assert_eq!(rig.mail.calls().len(), 1);
    assert_eq!(rig.wa.log().txs, 0);
    assert_eq!(rig.manual.log().txs, 0);

    let receipt = block_on(
        rig.delivery
            .deliver(VaultPack::new(VaultId::new(2), docs(&[21]))),
    )?;
    assert_eq!(receipt.method, DeliveryMethod::Whatsapp);
    assert_eq!(rig.mail.calls().len(), 1);
    assert_eq!(rig.wa.log().enqueues.len(), 1);
    assert_eq!(rig.manual.log().txs, 0);
    let (_, text) = rig
        .wa
        .log()
        .enqueues
        .first()
        .cloned()
        .unwrap_or_else(|| unreachable!());
    assert_eq!(
        payload(&text).get("chat_jid"),
        Some(&json!("wa-chat@s.whatsapp.net"))
    );
    assert_eq!(payload(&text).get("method"), Some(&json!("whatsapp")));

    let receipt = block_on(
        rig.delivery
            .deliver(VaultPack::new(VaultId::new(3), docs(&[31, 32, 33]))),
    )?;
    assert_eq!(receipt.method, DeliveryMethod::Manual);
    assert_eq!(rig.mail.calls().len(), 1);
    assert_eq!(rig.wa.log().enqueues.len(), 1);
    assert_eq!(rig.manual.log().enqueues.len(), 1);
    let (_, text) = rig
        .manual
        .log()
        .enqueues
        .first()
        .cloned()
        .unwrap_or_else(|| unreachable!());
    assert_eq!(
        payload(&text).get("chat_jid"),
        Some(&json!("lks-group@g.us"))
    );
    assert_eq!(payload(&text).get("method"), Some(&json!("manual")));
    assert_eq!(
        payload(&text).get("doc_version_ids"),
        Some(&json!([31, 32, 33]))
    );
    Ok(())
}

/// `VaultSender` fills all three slots of the Postgres port too.
#[cfg(feature = "postgres")]
#[test]
fn vault_sender_fills_pg_vault_delivery() {
    use toolaah_ports::VaultDelivery;
    use toolaah_vault::pg::PgVaultDelivery;

    fn is_port<T: VaultDelivery>() {}
    type Sender = VaultSender<FakeMail>;
    let _new: fn(sqlx::PgPool, Sender, Sender, Sender) -> PgVaultDelivery<Sender> =
        PgVaultDelivery::new;
    is_port::<PgVaultDelivery<Sender>>();
}
