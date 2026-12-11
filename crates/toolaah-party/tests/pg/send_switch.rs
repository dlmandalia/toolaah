//! `PgSendSwitchStore`: the three `SendSwitchStore` methods over `party_send_switch`.

use toolaah_party::party_service::CondWrite;
use toolaah_party::pg::PgSendSwitchStore;
use toolaah_party::send_switch::{SendSwitch, SendSwitchStore};
use toolaah_ports::ErrorCode;
use toolaah_types::{PartyId, Version};

use crate::{assert_err, rows_of, seed_le, seed_party, test_db};

fn switch(party_id: PartyId, send_on: bool, version: i32) -> SendSwitch {
    SendSwitch {
        party_id,
        send_on,
        version: Version::new(version),
    }
}

#[tokio::test]
async fn pg_get_switch_without_row_is_none_and_inserts_nothing() {
    let Some(db) = test_db("switch_get_none").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let store = PgSendSwitchStore::new(db.pool.clone());
    assert_eq!(store.get_switch(p).await, Ok(None));
    assert_eq!(rows_of(&db.pool, "party_send_switch", p).await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_switch_then_get() {
    let Some(db) = test_db("switch_insert").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let store = PgSendSwitchStore::new(db.pool.clone());

    assert_eq!(
        store.insert_switch(switch(p, true, 2)).await,
        Ok(CondWrite::Applied)
    );
    assert_eq!(store.get_switch(p).await, Ok(Some(switch(p, true, 2))));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_switch_existing_row_is_stale_and_unchanged() {
    let Some(db) = test_db("switch_insert_stale").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let store = PgSendSwitchStore::new(db.pool.clone());
    store.insert_switch(switch(p, false, 1)).await.unwrap();

    assert_eq!(
        store.insert_switch(switch(p, true, 2)).await,
        Ok(CondWrite::Stale)
    );
    assert_eq!(store.get_switch(p).await, Ok(Some(switch(p, false, 1))));
    assert_eq!(rows_of(&db.pool, "party_send_switch", p).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_switch_unknown_party_is_not_found() {
    let Some(db) = test_db("switch_fk").await else {
        return;
    };
    let store = PgSendSwitchStore::new(db.pool.clone());
    let ghost = PartyId::new(999);
    let err = store
        .insert_switch(SendSwitch::default_for(ghost))
        .await
        .unwrap_err();
    assert_err(&err, ErrorCode::NotFound, None);
    assert_eq!(err.detail, "party not found");
    assert_eq!(rows_of(&db.pool, "party_send_switch", ghost).await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_update_switch_flips_at_expected_version() {
    let Some(db) = test_db("switch_update").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let store = PgSendSwitchStore::new(db.pool.clone());
    store.insert_switch(switch(p, false, 1)).await.unwrap();

    assert_eq!(
        store
            .update_switch(Version::INITIAL, switch(p, true, 2))
            .await,
        Ok(CondWrite::Applied)
    );
    assert_eq!(store.get_switch(p).await, Ok(Some(switch(p, true, 2))));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_update_switch_stale_writes_nothing() {
    let Some(db) = test_db("switch_update_stale").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let store = PgSendSwitchStore::new(db.pool.clone());
    store.insert_switch(switch(p, false, 1)).await.unwrap();

    assert_eq!(
        store
            .update_switch(Version::new(4), switch(p, true, 5))
            .await,
        Ok(CondWrite::Stale)
    );
    assert_eq!(store.get_switch(p).await, Ok(Some(switch(p, false, 1))));
    assert_eq!(rows_of(&db.pool, "party_send_switch", p).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_update_switch_without_row_is_stale() {
    let Some(db) = test_db("switch_update_none").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let store = PgSendSwitchStore::new(db.pool.clone());
    assert_eq!(
        store
            .update_switch(Version::INITIAL, switch(p, true, 2))
            .await,
        Ok(CondWrite::Stale)
    );
    assert_eq!(rows_of(&db.pool, "party_send_switch", p).await, 0);
    db.drop_schema().await;
}
