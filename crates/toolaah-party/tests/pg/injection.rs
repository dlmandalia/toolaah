//! SQL injection: a quote-and-comment payload in `code`, alias and nickname is stored as data.

use std::sync::Arc;

use toolaah_party::contacts::{ContactInsert, ContactStore, NewContact};
use toolaah_party::numbers_alias::normalize_alias;
use toolaah_party::party_service::PartyStore;
use toolaah_party::pg::{PgContactStore, PgPartyService, PgPartyStore};
use toolaah_ports::{PartyCreate, PartyService};
use toolaah_types::Version;

use crate::{ctx, seed_le, test_db};

const PAYLOAD: &str = "'; DROP TABLE party; --";

#[tokio::test]
async fn pg_injection_payload_round_trips_as_data() {
    let Some(db) = test_db("injection").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let svc: Arc<dyn PartyService> = Arc::new(PgPartyService::new(db.pool.clone()));

    let party = svc
        .create(&ctx(), PartyCreate::new(PAYLOAD, PAYLOAD, le))
        .await
        .unwrap();
    let party = svc
        .add_alias(&ctx(), party.id, party.version, PAYLOAD.into())
        .await
        .unwrap();
    assert_eq!(party.version, Version::new(2));
    let contacts = PgContactStore::new(db.pool.clone());
    let ContactInsert::Inserted(cid) = contacts
        .insert_contact(
            party.id,
            NewContact {
                number: "919800000001".into(),
                nickname: PAYLOAD.into(),
                source_msg_id: PAYLOAD.into(),
            },
        )
        .await
        .unwrap()
    else {
        panic!("expected Inserted");
    };

    let rec = PgPartyStore::new(db.pool.clone())
        .get_party(party.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(rec.party.code, PAYLOAD);
    assert_eq!(rec.party.display_name, PAYLOAD);
    let alias: String =
        sqlx::query_scalar("SELECT alias_norm FROM party_alias WHERE party_id = $1")
            .bind(party.id.get())
            .fetch_one(&db.pool)
            .await
            .unwrap();
    // Aliases are stored normalised (trim, collapse spaces, lowercase); the payload is still data.
    assert_eq!(alias, normalize_alias(PAYLOAD));
    assert_eq!(alias, "'; drop table party; --");
    let c = contacts.get_contact(party.id, cid).await.unwrap().unwrap();
    assert_eq!(c.nickname, PAYLOAD);
    assert_eq!(c.source_msg_id, PAYLOAD);
    assert_eq!(
        contacts
            .update_nickname(party.id, cid, format!("{PAYLOAD}2"))
            .await,
        Ok(true)
    );

    let party_table: bool = sqlx::query_scalar("SELECT to_regclass('party') IS NOT NULL")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(party_table);
    db.drop_schema().await;
}
