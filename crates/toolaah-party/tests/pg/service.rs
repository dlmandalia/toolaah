//! `PgPartyService` as `Arc<dyn PartyService>` on the DB: the port contract of
//! `tests/party_service/port.rs`, plus `add_number` and `add_alias`.

use std::sync::Arc;

use toolaah_party::numbers_alias::NumberStore;
use toolaah_party::party_service::PartyCore;
use toolaah_party::pg::{PgNumberStore, PgPartyService, PgPartyStore};
use toolaah_ports::{Error, ErrorCode, Party, PartyCreate, PartyPatch, PartyRole, PartyService};
use toolaah_types::{PartyId, Version};

use crate::{assert_err, ctx, rows_of, seed_le, seed_party, test_db, version_of};

/// Stored `party_alias.alias_norm`s of party `id`, in id order.
async fn aliases_of(pool: &sqlx::PgPool, id: PartyId) -> Vec<String> {
    sqlx::query_scalar("SELECT alias_norm FROM party_alias WHERE party_id = $1 ORDER BY id")
        .bind(id.get())
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn pg_party_service_implements_port_on_db() {
    let Some(db) = test_db("svc_port").await else {
        return;
    };
    let le_own = seed_le(&db.pool, "own").await;
    let le_link = seed_le(&db.pool, "link").await;
    let svc: Arc<dyn PartyService> = Arc::new(PgPartyService::new(db.pool.clone()));
    let ctx = ctx();

    let mut body = PartyCreate::new("ACME", "Acme Bullion", le_own);
    body.tds_rate_bp = Some(10);
    body.roles = vec![PartyRole::Client];
    let created: Result<Party, Error> = svc.create(&ctx, body).await;
    let created = created.unwrap();
    assert_eq!(created.version, Version::INITIAL);
    assert_eq!(created.legal_entity_id, le_own);
    assert_eq!(created.roles, vec![PartyRole::Client]);
    assert_eq!(created.tds_rate_bp, Some(10));
    let id = created.id;

    let mut patch = PartyPatch::default();
    patch.display_name = Some("Acme Bullion Pvt".into());
    let edited = svc.edit(&ctx, id, created.version, patch).await.unwrap();
    assert_eq!(edited.version, Version::new(2));
    assert_eq!(edited.display_name, "Acme Bullion Pvt");
    // Fields not in the patch are unchanged.
    assert_eq!(edited.code, "ACME");
    assert_eq!(edited.legal_entity_id, le_own);
    assert_eq!(edited.tds_rate_bp, Some(10));
    assert_eq!(edited.roles, vec![PartyRole::Client]);

    let linked = svc
        .add_gst_co(&ctx, id, edited.version, le_link)
        .await
        .unwrap();
    assert_eq!(linked.version, Version::new(3));
    assert_eq!(linked.display_name, "Acme Bullion Pvt");
    assert_eq!(linked.legal_entity_id, le_own);

    // The DB holds what the port returned.
    assert_eq!(version_of(&db.pool, id).await, 3);
    // After the link the party has two GST companies, so a trade must pick one.
    let core = PartyCore::new(PgPartyStore::new(db.pool.clone()));
    assert_eq!(core.trade_gst_co(id, Some(le_link)).await, Ok(le_link));
    let err = core.trade_gst_co(id, None).await.unwrap_err();
    assert_err(
        &err,
        ErrorCode::Validation,
        Some(("legal_entity_id", "pick_required")),
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_party_service_create_taken_code_is_validation() {
    let Some(db) = test_db("svc_create_taken").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    seed_party(&db.pool, "ACME", le).await;
    let svc: Arc<dyn PartyService> = Arc::new(PgPartyService::new(db.pool.clone()));
    let err = svc
        .create(&ctx(), PartyCreate::new("ACME", "Again", le))
        .await
        .unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some(("code", "taken")));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_party_service_edit_stale_is_version_stale() {
    let Some(db) = test_db("svc_edit_stale").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let id = seed_party(&db.pool, "ACME", le).await;
    let svc: Arc<dyn PartyService> = Arc::new(PgPartyService::new(db.pool.clone()));
    let mut patch = PartyPatch::default();
    patch.display_name = Some("Changed".into());
    let err = svc
        .edit(&ctx(), id, Version::new(7), patch)
        .await
        .unwrap_err();
    assert_err(&err, ErrorCode::VersionStale, None);
    assert_eq!(version_of(&db.pool, id).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_party_service_add_number_new_and_same_party() {
    let Some(db) = test_db("svc_add_number").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let id = seed_party(&db.pool, "ACME", le).await;
    let svc: Arc<dyn PartyService> = Arc::new(PgPartyService::new(db.pool.clone()));

    let party = svc
        .add_number(&ctx(), id, Version::INITIAL, "+91 98000-00001".into())
        .await
        .unwrap();
    assert_eq!(party.version, Version::new(2));
    let numbers = PgNumberStore::new(db.pool.clone());
    assert_eq!(numbers.number_owner("919800000001").await, Ok(Some(id)));

    // Already this party's: unchanged, no write.
    let again = svc
        .add_number(&ctx(), id, Version::new(2), "919800000001".into())
        .await
        .unwrap();
    assert_eq!(again.version, Version::new(2));
    assert_eq!(version_of(&db.pool, id).await, 2);
    assert_eq!(rows_of(&db.pool, "party_number", id).await, 1);

    // Another party's number: VALIDATION, nothing written.
    let other = seed_party(&db.pool, "OTHER", le).await;
    let err = svc
        .add_number(&ctx(), other, Version::INITIAL, "919800000001".into())
        .await
        .unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some(("wa_number", "unique")));
    assert_eq!(version_of(&db.pool, other).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_party_service_add_alias_new_bumps_version() {
    let Some(db) = test_db("svc_alias_new").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let id = seed_party(&db.pool, "ACME", le).await;
    let svc: Arc<dyn PartyService> = Arc::new(PgPartyService::new(db.pool.clone()));

    let party = svc
        .add_alias(&ctx(), id, Version::INITIAL, "  Acme   Bhai ".into())
        .await
        .unwrap();

    assert_eq!(party.id, id);
    assert_eq!(party.version, Version::new(2));
    assert_eq!(party.code, "ACME");
    assert_eq!(version_of(&db.pool, id).await, 2);
    assert_eq!(aliases_of(&db.pool, id).await, vec!["acme bhai".to_owned()]);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_party_service_add_alias_same_party_is_unchanged() {
    let Some(db) = test_db("svc_alias_same").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let id = seed_party(&db.pool, "ACME", le).await;
    let svc: Arc<dyn PartyService> = Arc::new(PgPartyService::new(db.pool.clone()));
    svc.add_alias(&ctx(), id, Version::INITIAL, "Acme Bhai".into())
        .await
        .unwrap();

    let party = svc
        .add_alias(&ctx(), id, Version::new(2), "ACME BHAI".into())
        .await
        .unwrap();

    assert_eq!(party.version, Version::new(2));
    assert_eq!(version_of(&db.pool, id).await, 2);
    assert_eq!(rows_of(&db.pool, "party_alias", id).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_party_service_add_alias_other_party_is_validation_unique() {
    let Some(db) = test_db("svc_alias_other").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let owner = seed_party(&db.pool, "ACME", le).await;
    let id = seed_party(&db.pool, "OTHER", le).await;
    let svc: Arc<dyn PartyService> = Arc::new(PgPartyService::new(db.pool.clone()));
    svc.add_alias(&ctx(), owner, Version::INITIAL, "Acme Bhai".into())
        .await
        .unwrap();

    let err = svc
        .add_alias(&ctx(), id, Version::INITIAL, "acme bhai".into())
        .await
        .unwrap_err();

    assert_err(&err, ErrorCode::Validation, Some(("alias", "unique")));
    assert_eq!(version_of(&db.pool, id).await, 1);
    assert_eq!(rows_of(&db.pool, "party_alias", id).await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_party_service_add_alias_blank_is_validation_blank() {
    let Some(db) = test_db("svc_alias_blank").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let id = seed_party(&db.pool, "ACME", le).await;
    let svc: Arc<dyn PartyService> = Arc::new(PgPartyService::new(db.pool.clone()));
    let err = svc
        .add_alias(&ctx(), id, Version::INITIAL, " \t ".into())
        .await
        .unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some(("alias", "blank")));
    assert_eq!(version_of(&db.pool, id).await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_party_service_add_alias_stale_and_unknown() {
    let Some(db) = test_db("svc_alias_stale").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let id = seed_party(&db.pool, "ACME", le).await;
    let svc: Arc<dyn PartyService> = Arc::new(PgPartyService::new(db.pool.clone()));

    let err = svc
        .add_alias(&ctx(), id, Version::new(4), "Acme Bhai".into())
        .await
        .unwrap_err();
    assert_err(&err, ErrorCode::VersionStale, None);
    assert_eq!(version_of(&db.pool, id).await, 1);
    assert_eq!(rows_of(&db.pool, "party_alias", id).await, 0);

    let err = svc
        .add_alias(&ctx(), PartyId::new(999), Version::INITIAL, "Ghost".into())
        .await
        .unwrap_err();
    assert_err(&err, ErrorCode::NotFound, None);
    assert_eq!(err.detail, "party not found");
    db.drop_schema().await;
}
