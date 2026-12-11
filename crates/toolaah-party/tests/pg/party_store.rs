//! `PgPartyStore`: the six `PartyStore` methods over `party`, `party_role` and `party_gst_co`.

use toolaah_party::party_service::{CondWrite, PartyStore};
use toolaah_party::pg::PgPartyStore;
use toolaah_ports::{ErrorCode, PartyCreate, PartyRole};
use toolaah_types::{PartyId, Version};

use crate::{assert_err, rows_of, seed_le, seed_party, seed_role, test_db, version_of};

#[tokio::test]
async fn pg_get_party_reads_roles_and_gst_cos_in_id_order() {
    let Some(db) = test_db("get_party").await else {
        return;
    };
    let own = seed_le(&db.pool, "own").await;
    let a = seed_le(&db.pool, "a").await;
    let b = seed_le(&db.pool, "b").await;
    let id = seed_party(&db.pool, "ACME", own).await;
    seed_role(&db.pool, id, "supplier").await;
    seed_role(&db.pool, id, "client").await;
    for le in [b, a] {
        sqlx::query("INSERT INTO party_gst_co (party_id, legal_entity_id) VALUES ($1, $2)")
            .bind(id.get())
            .bind(le.get())
            .execute(&db.pool)
            .await
            .unwrap();
    }
    let store = PgPartyStore::new(db.pool.clone());

    let rec = store.get_party(id).await.unwrap().unwrap();
    assert_eq!(rec.party.id, id);
    assert_eq!(rec.party.version, Version::INITIAL);
    assert_eq!(rec.party.code, "ACME");
    assert_eq!(rec.party.display_name, "ACME Ltd");
    assert_eq!(rec.party.legal_entity_id, own);
    assert_eq!(rec.party.tds_rate_bp, Some(10));
    assert_eq!(
        rec.party.roles,
        vec![PartyRole::Supplier, PartyRole::Client]
    );
    assert_eq!(rec.gst_cos, vec![b, a]);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_get_party_unknown_is_none() {
    let Some(db) = test_db("get_party_none").await else {
        return;
    };
    let store = PgPartyStore::new(db.pool.clone());
    assert_eq!(store.get_party(PartyId::new(999)).await, Ok(None));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_legal_entity_exists_true_and_false() {
    let Some(db) = test_db("le_exists").await else {
        return;
    };
    let store = PgPartyStore::new(db.pool.clone());
    let unknown = toolaah_types::LegalEntityId::new(999);
    assert_eq!(store.legal_entity_exists(unknown).await, Ok(false));
    let le = seed_le(&db.pool, "own").await;
    assert_eq!(store.legal_entity_exists(le).await, Ok(true));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_code_in_use_is_exact_and_honours_exclude() {
    let Some(db) = test_db("code_in_use").await else {
        return;
    };
    let store = PgPartyStore::new(db.pool.clone());
    // Empty table: nothing is in use.
    assert_eq!(store.code_in_use("ACME".into(), None).await, Ok(false));
    let le = seed_le(&db.pool, "own").await;
    let acme = seed_party(&db.pool, "ACME", le).await;
    let other = seed_party(&db.pool, "OTHER", le).await;
    assert_eq!(store.code_in_use("ACME".into(), None).await, Ok(true));
    assert_eq!(store.code_in_use("acme".into(), None).await, Ok(false));
    assert_eq!(store.code_in_use("ACME ".into(), None).await, Ok(false));
    assert_eq!(
        store.code_in_use("ACME".into(), Some(acme)).await,
        Ok(false)
    );
    assert_eq!(
        store.code_in_use("ACME".into(), Some(other)).await,
        Ok(true)
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_party_keeps_roles_order_at_version_1() {
    let Some(db) = test_db("insert_party").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let store = PgPartyStore::new(db.pool.clone());
    let mut body = PartyCreate::new("ACME", "Acme Bullion", le);
    body.tds_rate_bp = Some(25);
    body.roles = vec![PartyRole::Supplier, PartyRole::Client];

    let id = store.insert_party(body).await.unwrap();

    let rec = store.get_party(id).await.unwrap().unwrap();
    assert_eq!(rec.party.version, Version::INITIAL);
    assert_eq!(rec.party.code, "ACME");
    assert_eq!(rec.party.display_name, "Acme Bullion");
    assert_eq!(rec.party.tds_rate_bp, Some(25));
    assert_eq!(
        rec.party.roles,
        vec![PartyRole::Supplier, PartyRole::Client]
    );
    assert!(rec.gst_cos.is_empty());
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_party_tds_none_reads_column_default_10() {
    let Some(db) = test_db("insert_party_tds").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let store = PgPartyStore::new(db.pool.clone());
    let id = store
        .insert_party(PartyCreate::new("ACME", "Acme Bullion", le))
        .await
        .unwrap();
    let rec = store.get_party(id).await.unwrap().unwrap();
    assert_eq!(rec.party.tds_rate_bp, Some(10));
    // Empty roles insert no role rows.
    assert!(rec.party.roles.is_empty());
    assert_eq!(rows_of(&db.pool, "party_role", id).await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_party_taken_code_is_validation_and_writes_nothing() {
    let Some(db) = test_db("insert_party_taken").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    seed_party(&db.pool, "ACME", le).await;
    let store = PgPartyStore::new(db.pool.clone());
    let mut body = PartyCreate::new("ACME", "Second", le);
    body.roles = vec![PartyRole::Client];

    let err = store.insert_party(body).await.unwrap_err();

    assert_err(&err, ErrorCode::Validation, Some(("code", "taken")));
    assert!(!err.detail.contains("ACME"), "{err:?}");
    let parties: i64 = sqlx::query_scalar("SELECT count(*) FROM party")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    let roles: i64 = sqlx::query_scalar("SELECT count(*) FROM party_role")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!((parties, roles), (1, 0));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_update_party_writes_fields_and_replaces_roles() {
    let Some(db) = test_db("update_party").await else {
        return;
    };
    let own = seed_le(&db.pool, "own").await;
    let new_le = seed_le(&db.pool, "new").await;
    let store = PgPartyStore::new(db.pool.clone());
    let mut body = PartyCreate::new("ACME", "Acme Bullion", own);
    body.tds_rate_bp = Some(25);
    body.roles = vec![PartyRole::Client];
    let id = store.insert_party(body).await.unwrap();

    let mut party = store.get_party(id).await.unwrap().unwrap().party;
    party.version = Version::new(2);
    party.code = "ACME2".into();
    party.display_name = "Acme Two".into();
    party.legal_entity_id = new_le;
    party.tds_rate_bp = Some(50);
    party.roles = vec![PartyRole::Supplier, PartyRole::Client];
    assert_eq!(
        store.update_party(Version::INITIAL, party.clone()).await,
        Ok(CondWrite::Applied)
    );
    let rec = store.get_party(id).await.unwrap().unwrap();
    assert_eq!(rec.party, party);

    // `tds_rate_bp: None` keeps the stored value.
    party.version = Version::new(3);
    party.tds_rate_bp = None;
    party.roles = vec![];
    assert_eq!(
        store.update_party(Version::new(2), party).await,
        Ok(CondWrite::Applied)
    );
    let rec = store.get_party(id).await.unwrap().unwrap();
    assert_eq!(rec.party.version, Version::new(3));
    assert_eq!(rec.party.tds_rate_bp, Some(50));
    assert!(rec.party.roles.is_empty());
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_update_party_stale_writes_nothing() {
    let Some(db) = test_db("update_party_stale").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let store = PgPartyStore::new(db.pool.clone());
    let mut body = PartyCreate::new("ACME", "Acme Bullion", le);
    body.roles = vec![PartyRole::Client];
    let id = store.insert_party(body).await.unwrap();
    let before = store.get_party(id).await.unwrap().unwrap();

    let mut party = before.party.clone();
    party.version = Version::new(6);
    party.display_name = "Changed".into();
    party.roles = vec![PartyRole::Supplier];
    assert_eq!(
        store.update_party(Version::new(5), party).await,
        Ok(CondWrite::Stale)
    );

    assert_eq!(store.get_party(id).await.unwrap().unwrap(), before);
    assert_eq!(version_of(&db.pool, id).await, 1);
    assert_eq!(rows_of(&db.pool, "party_role", id).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_update_party_unknown_is_stale() {
    let Some(db) = test_db("update_party_none").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let store = PgPartyStore::new(db.pool.clone());
    let mut party = toolaah_ports::Party::new(
        PartyId::new(999),
        Version::new(2),
        PartyCreate::new("GHOST", "Ghost", le),
    );
    party.roles = vec![PartyRole::Client];
    assert_eq!(
        store.update_party(Version::INITIAL, party).await,
        Ok(CondWrite::Stale)
    );
    let roles: i64 = sqlx::query_scalar("SELECT count(*) FROM party_role")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert_eq!(roles, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_gst_co_links_and_bumps_version() {
    let Some(db) = test_db("insert_gst_co").await else {
        return;
    };
    let own = seed_le(&db.pool, "own").await;
    let link = seed_le(&db.pool, "link").await;
    let id = seed_party(&db.pool, "ACME", own).await;
    let store = PgPartyStore::new(db.pool.clone());

    assert_eq!(
        store
            .insert_gst_co(id, Version::INITIAL, Version::new(2), link)
            .await,
        Ok(CondWrite::Applied)
    );

    let rec = store.get_party(id).await.unwrap().unwrap();
    assert_eq!(rec.party.version, Version::new(2));
    assert_eq!(rec.gst_cos, vec![link]);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_gst_co_stale_writes_nothing() {
    let Some(db) = test_db("insert_gst_co_stale").await else {
        return;
    };
    let own = seed_le(&db.pool, "own").await;
    let link = seed_le(&db.pool, "link").await;
    let id = seed_party(&db.pool, "ACME", own).await;
    let store = PgPartyStore::new(db.pool.clone());

    assert_eq!(
        store
            .insert_gst_co(id, Version::new(4), Version::new(5), link)
            .await,
        Ok(CondWrite::Stale)
    );

    assert_eq!(version_of(&db.pool, id).await, 1);
    assert_eq!(rows_of(&db.pool, "party_gst_co", id).await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_gst_co_unknown_party_is_stale() {
    let Some(db) = test_db("insert_gst_co_none").await else {
        return;
    };
    let link = seed_le(&db.pool, "link").await;
    let store = PgPartyStore::new(db.pool.clone());
    let ghost = PartyId::new(999);
    assert_eq!(
        store
            .insert_gst_co(ghost, Version::INITIAL, Version::new(2), link)
            .await,
        Ok(CondWrite::Stale)
    );
    assert_eq!(rows_of(&db.pool, "party_gst_co", ghost).await, 0);
    db.drop_schema().await;
}
