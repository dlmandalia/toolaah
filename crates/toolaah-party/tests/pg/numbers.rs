//! `PgNumberStore`: the three `NumberStore` methods over `party` and `party_number`.

use toolaah_party::numbers_alias::NumberStore;
use toolaah_party::pg::PgNumberStore;
use toolaah_ports::{ErrorCode, PartyRole};
use toolaah_types::{PartyId, Version};

use crate::{assert_err, rows_of, seed_le, seed_party, seed_role, test_db, version_of};

#[tokio::test]
async fn pg_number_store_get_party_with_roles_and_unknown() {
    let Some(db) = test_db("num_get_party").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let id = seed_party(&db.pool, "ACME", le).await;
    seed_role(&db.pool, id, "client").await;
    let store = PgNumberStore::new(db.pool.clone());

    let party = store.get_party(id).await.unwrap().unwrap();
    assert_eq!(party.id, id);
    assert_eq!(party.version, Version::INITIAL);
    assert_eq!(party.code, "ACME");
    assert_eq!(party.roles, vec![PartyRole::Client]);
    assert_eq!(store.get_party(PartyId::new(999)).await, Ok(None));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_number_owner_is_exact() {
    let Some(db) = test_db("num_owner").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let id = seed_party(&db.pool, "ACME", le).await;
    let store = PgNumberStore::new(db.pool.clone());
    assert_eq!(store.number_owner("919800000001").await, Ok(None));
    sqlx::query("INSERT INTO party_number (party_id, wa_number) VALUES ($1, $2)")
        .bind(id.get())
        .bind("919800000001")
        .execute(&db.pool)
        .await
        .unwrap();

    assert_eq!(store.number_owner("919800000001").await, Ok(Some(id)));
    // The caller normalises; the store compares as given.
    assert_eq!(store.number_owner("+91 98000 00001").await, Ok(None));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_number_bumps_version_and_returns_party() {
    let Some(db) = test_db("num_insert").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let id = seed_party(&db.pool, "ACME", le).await;
    seed_role(&db.pool, id, "supplier").await;
    let store = PgNumberStore::new(db.pool.clone());

    let party = store
        .insert_number(id, Version::INITIAL, "919800000001")
        .await
        .unwrap();

    assert_eq!(party.id, id);
    assert_eq!(party.version, Version::new(2));
    assert_eq!(party.roles, vec![PartyRole::Supplier]);
    assert_eq!(version_of(&db.pool, id).await, 2);
    assert_eq!(store.number_owner("919800000001").await, Ok(Some(id)));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_number_stale_is_version_stale_and_writes_nothing() {
    let Some(db) = test_db("num_insert_stale").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let id = seed_party(&db.pool, "ACME", le).await;
    let store = PgNumberStore::new(db.pool.clone());

    let err = store
        .insert_number(id, Version::new(3), "919800000001")
        .await
        .unwrap_err();

    assert_err(&err, ErrorCode::VersionStale, None);
    assert_eq!(version_of(&db.pool, id).await, 1);
    assert_eq!(rows_of(&db.pool, "party_number", id).await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_number_unknown_party_is_version_stale() {
    let Some(db) = test_db("num_insert_none").await else {
        return;
    };
    let store = PgNumberStore::new(db.pool.clone());
    let ghost = PartyId::new(999);
    let err = store
        .insert_number(ghost, Version::INITIAL, "919800000001")
        .await
        .unwrap_err();
    assert_err(&err, ErrorCode::VersionStale, None);
    assert_eq!(rows_of(&db.pool, "party_number", ghost).await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_number_held_by_other_party_rolls_back_the_bump() {
    let Some(db) = test_db("num_insert_race").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let id = seed_party(&db.pool, "ACME", le).await;
    let other = seed_party(&db.pool, "OTHER", le).await;
    sqlx::query("INSERT INTO party_number (party_id, wa_number) VALUES ($1, $2)")
        .bind(other.get())
        .bind("919800000001")
        .execute(&db.pool)
        .await
        .unwrap();
    let store = PgNumberStore::new(db.pool.clone());

    // A race past the core's pre-check hits the unique index after the version bump.
    let err = store
        .insert_number(id, Version::INITIAL, "919800000001")
        .await
        .unwrap_err();

    assert_err(&err, ErrorCode::Validation, Some(("wa_number", "unique")));
    assert!(!err.detail.contains("919800000001"), "{err:?}");
    assert_eq!(version_of(&db.pool, id).await, 1);
    assert_eq!(rows_of(&db.pool, "party_number", id).await, 0);
    db.drop_schema().await;
}
