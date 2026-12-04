//! `PgVaultStore`: list, get and insert on `vault` (sql/0004).

use toolaah_ports::DeliveryMethod;
use toolaah_types::Version;
use toolaah_vault::pg::PgVaultStore;
use toolaah_vault::vaults::{NewVault, Vault};

use crate::{seeded, test_db, unknown};

fn new_vault(name: &str, active: bool) -> NewVault {
    NewVault {
        name: name.to_owned(),
        active,
    }
}

fn by_id(mut vaults: Vec<Vault>) -> Vec<Vault> {
    vaults.sort_by_key(|v| v.id.get());
    vaults
}

#[tokio::test]
async fn list_returns_seeded_vaults() {
    let Some(db) = test_db("list_seeded").await else {
        return;
    };
    let store = PgVaultStore::new(db.pool.clone());

    let vaults = by_id(store.list().await.unwrap());

    assert_eq!(vaults.len(), 2, "sql/0004 seeds two vaults");
    let ahmedabad = vaults
        .iter()
        .find(|v| v.name.ends_with("Ahmedabad"))
        .unwrap();
    let gift = vaults
        .iter()
        .find(|v| v.name.ends_with("Gift City"))
        .unwrap();
    assert!(ahmedabad.active);
    assert!(!gift.active, "Gift City is seeded inactive");
    for v in &vaults {
        assert_eq!(v.version, Version::INITIAL);
        assert_eq!(v.delivery_method, None);
        assert_eq!(v.method_cfg, "{}");
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn list_includes_inserted_vaults() {
    let Some(db) = test_db("list_insert").await else {
        return;
    };
    let store = PgVaultStore::new(db.pool.clone());

    let a = store.insert(new_vault("Vault A", true)).await.unwrap();
    let b = store.insert(new_vault("Vault B", false)).await.unwrap();
    let vaults = by_id(store.list().await.unwrap());

    assert_eq!(vaults.len(), 4);
    assert!(vaults.contains(&a));
    assert!(vaults.contains(&b));
    db.drop_schema().await;
}

#[tokio::test]
async fn list_empty_table_is_empty() {
    let Some(db) = test_db("list_empty").await else {
        return;
    };
    sqlx::query("DELETE FROM vault")
        .execute(&db.pool)
        .await
        .unwrap();
    let store = PgVaultStore::new(db.pool.clone());

    assert_eq!(store.list().await.unwrap(), Vec::new());
    db.drop_schema().await;
}

#[tokio::test]
async fn get_known_id_returns_row() {
    let Some(db) = test_db("get_found").await else {
        return;
    };
    let id = seeded(&db.pool, "Gift City").await;
    let store = PgVaultStore::new(db.pool.clone());

    let vault = store.get(id).await.unwrap().unwrap();

    assert_eq!(vault.id, id);
    assert!(vault.name.ends_with("Gift City"));
    assert!(!vault.active);
    assert_eq!(vault.version, Version::INITIAL);
    assert_eq!(vault.delivery_method, None);
    assert_eq!(vault.method_cfg, "{}");
    db.drop_schema().await;
}

#[tokio::test]
async fn get_unknown_id_is_none() {
    let Some(db) = test_db("get_unknown").await else {
        return;
    };
    let id = unknown(&db.pool).await;
    let store = PgVaultStore::new(db.pool.clone());

    assert_eq!(store.get(id).await.unwrap(), None);
    db.drop_schema().await;
}

#[tokio::test]
async fn insert_returns_stored_row() {
    let Some(db) = test_db("insert").await else {
        return;
    };
    let store = PgVaultStore::new(db.pool.clone());

    for active in [true, false] {
        let vault = store.insert(new_vault(" Mumbai ", active)).await.unwrap();

        assert!(vault.id.get() > 0);
        assert_eq!(vault.version, Version::INITIAL);
        assert_eq!(vault.name, " Mumbai ", "the store keeps the name as given");
        assert_eq!(vault.active, active);
        assert_eq!(vault.delivery_method, None);
        assert_eq!(vault.method_cfg, "{}");
        assert_eq!(store.get(vault.id).await.unwrap(), Some(vault));
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn get_reads_email_method() {
    let Some(db) = test_db("get_email").await else {
        return;
    };
    let id = seeded(&db.pool, "Ahmedabad").await;
    sqlx::query("UPDATE vault SET delivery_method = $1 WHERE id = $2")
        .bind("email")
        .bind(id.get())
        .execute(&db.pool)
        .await
        .unwrap();
    let store = PgVaultStore::new(db.pool.clone());

    let vault = store.get(id).await.unwrap().unwrap();

    assert_eq!(vault.delivery_method, Some(DeliveryMethod::Email));
    db.drop_schema().await;
}

#[tokio::test]
async fn insert_injection_name_is_stored_verbatim() {
    let Some(db) = test_db("injection").await else {
        return;
    };
    let store = PgVaultStore::new(db.pool.clone());
    let name = "x'); DROP TABLE vault; --";

    let vault = store.insert(new_vault(name, true)).await.unwrap();

    assert_eq!(vault.name, name);
    let vaults = store.list().await.unwrap();
    assert_eq!(vaults.len(), 3, "the table is still there with every row");
    assert!(vaults.iter().any(|v| v.name == name));
    db.drop_schema().await;
}
