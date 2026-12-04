//! `PgVaultLookup::vault`: the delivery view of a `vault` row (sql/0004).

use toolaah_vault::delivery::{MethodCfg, VaultLookup, VaultRecord};
use toolaah_vault::pg::PgVaultLookup;

use crate::{seed, seeded, test_db, unknown};

#[tokio::test]
async fn vault_unknown_id_is_none() {
    let Some(db) = test_db("lookup_unknown").await else {
        return;
    };
    let id = unknown(&db.pool).await;
    let lookup = PgVaultLookup::new(db.pool.clone());

    assert_eq!(lookup.vault(id).await.unwrap(), None);
    db.drop_schema().await;
}

#[tokio::test]
async fn vault_null_method_is_none() {
    let Some(db) = test_db("lookup_null").await else {
        return;
    };
    let id = seeded(&db.pool, "Ahmedabad").await;
    let lookup = PgVaultLookup::new(db.pool.clone());

    let record = lookup.vault(id).await.unwrap();

    assert_eq!(
        record,
        Some(VaultRecord {
            id,
            active: true,
            delivery_method: None,
            method_cfg: MethodCfg::default(),
        })
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn vault_reads_email_to() {
    let Some(db) = test_db("lookup_to").await else {
        return;
    };
    let id = seed(&db.pool, true, Some("email"), r#"{"to":"a@vault.example"}"#).await;
    let lookup = PgVaultLookup::new(db.pool.clone());

    let record = lookup.vault(id).await.unwrap().unwrap();

    assert_eq!(record.delivery_method.as_deref(), Some("email"));
    assert_eq!(record.method_cfg.to.as_deref(), Some("a@vault.example"));
    assert_eq!(record.method_cfg.chat, None);
    db.drop_schema().await;
}

#[tokio::test]
async fn vault_reads_chat() {
    let Some(db) = test_db("lookup_chat").await else {
        return;
    };
    let id = seed(
        &db.pool,
        true,
        Some("whatsapp"),
        r#"{"chat":"chat-9","to":null}"#,
    )
    .await;
    let lookup = PgVaultLookup::new(db.pool.clone());

    let record = lookup.vault(id).await.unwrap().unwrap();

    assert_eq!(record.delivery_method.as_deref(), Some("whatsapp"));
    assert_eq!(record.method_cfg.chat.as_deref(), Some("chat-9"));
    assert_eq!(record.method_cfg.to, None, "a JSON null reads as None");
    db.drop_schema().await;
}

#[tokio::test]
async fn vault_inactive_row() {
    let Some(db) = test_db("lookup_inactive").await else {
        return;
    };
    let id = seeded(&db.pool, "Gift City").await;
    let lookup = PgVaultLookup::new(db.pool.clone());

    let record = lookup.vault(id).await.unwrap().unwrap();

    assert_eq!(record.id, id);
    assert!(!record.active);
    db.drop_schema().await;
}
