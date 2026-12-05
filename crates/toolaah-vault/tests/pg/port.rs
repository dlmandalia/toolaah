//! `PgVaultDelivery` behind `Arc<dyn VaultDelivery>` on the database, with recording senders.

use std::sync::Arc;

use toolaah_ports::{DeliveryMethod, ErrorCode, VaultDelivery, VaultPack, VaultReceipt};
use toolaah_types::{DocVersionId, VaultId};
use toolaah_vault::delivery::SendRequest;
use toolaah_vault::pg::PgVaultDelivery;

use crate::{FakeSender, TestDb, seed, seeded, test_db, unknown};

struct Rig {
    port: Arc<dyn VaultDelivery>,
    email: FakeSender,
    whatsapp: FakeSender,
    manual: FakeSender,
}

impl Rig {
    fn new(db: &TestDb) -> Rig {
        let (email, whatsapp, manual) = (
            FakeSender::default(),
            FakeSender::default(),
            FakeSender::default(),
        );
        let port: Arc<dyn VaultDelivery> = Arc::new(PgVaultDelivery::new(
            db.pool.clone(),
            email.clone(),
            whatsapp.clone(),
            manual.clone(),
        ));
        Rig {
            port,
            email,
            whatsapp,
            manual,
        }
    }

    fn sends(&self) -> usize {
        self.email.calls().len() + self.whatsapp.calls().len() + self.manual.calls().len()
    }
}

fn docs() -> Vec<DocVersionId> {
    [7, 5, 7].into_iter().map(DocVersionId::new).collect()
}

fn pack(id: VaultId) -> VaultPack {
    VaultPack::new(id, docs())
}

/// Delivers to a vault seeded with `method` and `cfg`; checks the receipt and that only the
/// method's own sender got the one request.
async fn delivers(name: &str, method: &str, cfg: &str, want: DeliveryMethod, target: &str) {
    let Some(db) = test_db(name).await else {
        return;
    };
    let id = seed(&db.pool, true, Some(method), cfg).await;
    let rig = Rig::new(&db);

    let receipt = rig.port.deliver(pack(id)).await.unwrap();

    assert_eq!(receipt, VaultReceipt::new(want));
    let expected = vec![SendRequest {
        vault_id: id,
        target: target.to_owned(),
        docs: docs(),
    }];
    let (own, others) = match want {
        DeliveryMethod::Email => (&rig.email, [&rig.whatsapp, &rig.manual]),
        DeliveryMethod::Whatsapp => (&rig.whatsapp, [&rig.email, &rig.manual]),
        _ => (&rig.manual, [&rig.email, &rig.whatsapp]),
    };
    assert_eq!(own.calls(), expected, "{want:?}: one call");
    for other in others {
        assert!(
            other.calls().is_empty(),
            "{want:?}: other senders get nothing"
        );
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn port_delivers_by_email() {
    delivers(
        "port_email",
        "email",
        r#"{"to":"a@vault.example"}"#,
        DeliveryMethod::Email,
        "a@vault.example",
    )
    .await;
}

#[tokio::test]
async fn port_delivers_by_whatsapp() {
    delivers(
        "port_whatsapp",
        "whatsapp",
        r#"{"chat":"chat-2"}"#,
        DeliveryMethod::Whatsapp,
        "chat-2",
    )
    .await;
}

#[tokio::test]
async fn port_delivers_by_manual() {
    delivers(
        "port_manual",
        "manual",
        r#"{"to":"unused@vault.example","chat":"group-3"}"#,
        DeliveryMethod::Manual,
        "group-3",
    )
    .await;
}

#[tokio::test]
async fn port_unknown_vault_is_not_found() {
    let Some(db) = test_db("port_not_found").await else {
        return;
    };
    let id = unknown(&db.pool).await;
    let rig = Rig::new(&db);

    let err = rig.port.deliver(pack(id)).await.unwrap_err();

    assert_eq!(err.code, ErrorCode::NotFound);
    assert_eq!(rig.sends(), 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn port_null_method_is_validation() {
    let Some(db) = test_db("port_null_method").await else {
        return;
    };
    let id = seeded(&db.pool, "Ahmedabad").await;
    let rig = Rig::new(&db);

    let err = rig.port.deliver(pack(id)).await.unwrap_err();

    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(err.fields.len(), 1);
    assert_eq!(err.fields.first().unwrap().path, "vault.delivery_method");
    assert_eq!(rig.sends(), 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn port_inactive_vault_is_validation() {
    let Some(db) = test_db("port_inactive").await else {
        return;
    };
    let id = seed(
        &db.pool,
        false,
        Some("email"),
        r#"{"to":"a@vault.example"}"#,
    )
    .await;
    let rig = Rig::new(&db);

    let err = rig.port.deliver(pack(id)).await.unwrap_err();

    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(err.fields.len(), 1);
    assert_eq!(err.fields.first().unwrap().path, "vault.active");
    assert_eq!(rig.sends(), 0);
    db.drop_schema().await;
}
