//! `PgContactStore`: the five `ContactStore` methods over `party_contact`, each scoped to its party.

use toolaah_party::contacts::{Contact, ContactId, ContactInsert, ContactStore, NewContact};
use toolaah_party::pg::PgContactStore;
use toolaah_ports::ErrorCode;
use toolaah_types::PartyId;

use crate::{assert_err, rows_of, seed_le, seed_party, test_db};

fn new_contact(number: &str, nickname: &str) -> NewContact {
    NewContact {
        number: number.into(),
        nickname: nickname.into(),
        source_msg_id: format!("msg-{number}"),
    }
}

fn inserted(r: ContactInsert) -> ContactId {
    match r {
        ContactInsert::Inserted(id) => id,
        ContactInsert::Duplicate => panic!("expected Inserted"),
    }
}

#[tokio::test]
async fn pg_insert_contact_and_list_in_id_order() {
    let Some(db) = test_db("contact_list").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let store = PgContactStore::new(db.pool.clone());

    let first = inserted(
        store
            .insert_contact(p, new_contact("919800000002", "Ravi"))
            .await
            .unwrap(),
    );
    let second = inserted(
        store
            .insert_contact(p, new_contact("919800000001", "Ravi office"))
            .await
            .unwrap(),
    );

    let list = store.list_contacts(p).await.unwrap();
    assert_eq!(
        list,
        vec![
            Contact {
                id: first,
                party_id: p,
                number: "919800000002".into(),
                nickname: "Ravi".into(),
                source_msg_id: "msg-919800000002".into(),
            },
            Contact {
                id: second,
                party_id: p,
                number: "919800000001".into(),
                nickname: "Ravi office".into(),
                source_msg_id: "msg-919800000001".into(),
            },
        ]
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_list_contacts_empty_for_party_without_contacts() {
    let Some(db) = test_db("contact_list_empty").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let store = PgContactStore::new(db.pool.clone());
    assert_eq!(store.list_contacts(p).await, Ok(vec![]));
    assert_eq!(store.list_contacts(PartyId::new(999)).await, Ok(vec![]));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_contact_duplicate_is_duplicate_and_writes_nothing() {
    let Some(db) = test_db("contact_dup").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let q = seed_party(&db.pool, "OTHER", le).await;
    let store = PgContactStore::new(db.pool.clone());
    store
        .insert_contact(p, new_contact("919800000001", "Ravi"))
        .await
        .unwrap();

    assert_eq!(
        store
            .insert_contact(p, new_contact("919800000001", "Someone else"))
            .await,
        Ok(ContactInsert::Duplicate)
    );
    assert_eq!(rows_of(&db.pool, "party_contact", p).await, 1);
    let list = store.list_contacts(p).await.unwrap();
    assert_eq!(list[0].nickname, "Ravi");

    // The same number under another party is its own row (V14).
    assert!(matches!(
        store
            .insert_contact(q, new_contact("919800000001", "Ravi"))
            .await,
        Ok(ContactInsert::Inserted(_))
    ));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_insert_contact_unknown_party_is_not_found() {
    let Some(db) = test_db("contact_fk").await else {
        return;
    };
    let store = PgContactStore::new(db.pool.clone());
    let ghost = PartyId::new(999);
    let err = store
        .insert_contact(ghost, new_contact("919800000001", "Ravi"))
        .await
        .unwrap_err();
    assert_err(&err, ErrorCode::NotFound, None);
    assert_eq!(err.detail, "party not found");
    assert_eq!(rows_of(&db.pool, "party_contact", ghost).await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_get_contact_found_and_unknown() {
    let Some(db) = test_db("contact_get").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let store = PgContactStore::new(db.pool.clone());
    let id = inserted(
        store
            .insert_contact(p, new_contact("919800000001", "Ravi"))
            .await
            .unwrap(),
    );

    let c = store.get_contact(p, id).await.unwrap().unwrap();
    assert_eq!(c.id, id);
    assert_eq!(c.party_id, p);
    assert_eq!(c.nickname, "Ravi");
    assert_eq!(store.get_contact(p, ContactId::new(999)).await, Ok(None));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_update_nickname_found_and_unknown() {
    let Some(db) = test_db("contact_nick").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let store = PgContactStore::new(db.pool.clone());
    let id = inserted(
        store
            .insert_contact(p, new_contact("919800000001", "Ravi"))
            .await
            .unwrap(),
    );

    assert_eq!(
        store.update_nickname(p, id, "Ravi bhai".into()).await,
        Ok(true)
    );
    let c = store.get_contact(p, id).await.unwrap().unwrap();
    assert_eq!(c.nickname, "Ravi bhai");
    assert_eq!(
        store
            .update_nickname(p, ContactId::new(999), "x".into())
            .await,
        Ok(false)
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_delete_contact_found_and_unknown() {
    let Some(db) = test_db("contact_delete").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let store = PgContactStore::new(db.pool.clone());
    let id = inserted(
        store
            .insert_contact(p, new_contact("919800000001", "Ravi"))
            .await
            .unwrap(),
    );

    assert_eq!(store.delete_contact(p, id).await, Ok(true));
    assert_eq!(store.get_contact(p, id).await, Ok(None));
    assert_eq!(store.delete_contact(p, id).await, Ok(false));
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_null_nickname_and_source_read_as_empty() {
    let Some(db) = test_db("contact_null").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let raw: i64 = sqlx::query_scalar(
        "INSERT INTO party_contact (party_id, number, nickname, source_msg_id) \
         VALUES ($1, $2, NULL, NULL) RETURNING id",
    )
    .bind(p.get())
    .bind("919800000001")
    .fetch_one(&db.pool)
    .await
    .unwrap();
    let store = PgContactStore::new(db.pool.clone());

    let c = store
        .get_contact(p, ContactId::new(raw))
        .await
        .unwrap()
        .unwrap();
    assert_eq!((c.nickname.as_str(), c.source_msg_id.as_str()), ("", ""));
    let list = store.list_contacts(p).await.unwrap();
    assert_eq!(
        (list[0].nickname.as_str(), list[0].source_msg_id.as_str()),
        ("", "")
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_other_partys_contact_is_invisible() {
    let Some(db) = test_db("contact_scope").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let q = seed_party(&db.pool, "OTHER", le).await;
    let store = PgContactStore::new(db.pool.clone());
    let qs = inserted(
        store
            .insert_contact(q, new_contact("919800000001", "Q contact"))
            .await
            .unwrap(),
    );
    let before = store.get_contact(q, qs).await.unwrap().unwrap();

    assert_eq!(store.get_contact(p, qs).await, Ok(None));
    assert_eq!(
        store.update_nickname(p, qs, "hijack".into()).await,
        Ok(false)
    );
    assert_eq!(store.delete_contact(p, qs).await, Ok(false));

    assert_eq!(store.get_contact(q, qs).await, Ok(Some(before)));
    db.drop_schema().await;
}
