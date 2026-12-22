//! #962 CR-204: `ContactsCore` over `PgContactStore` stores `party_contact.number` in the FR-74
//! normalized form the WA sender lookup searches for, and `0231_party_contact_normalize.sql`
//! rewrites existing rows the same way.

use sqlx::{AssertSqlSafe, PgPool, Postgres, Transaction};
use toolaah_party::contacts::{ContactsCore, NewContact};
use toolaah_party::jid_lookup::JidReader;
use toolaah_party::pg::{PgContactStore, PgJidReader};
use toolaah_ports::ErrorCode;

use crate::{assert_err, ctx, rows_of, seed_le, seed_party, test_db};

/// The caller's transaction shape for the report query, as in `jid.rs`.
async fn read_only_tx(pool: &PgPool) -> Transaction<'static, Postgres> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx
}

/// Applies `contracts/sql/0231_party_contact_normalize.sql` to the test schema.
async fn apply_0231(pool: &PgPool) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/sql/0231_party_contact_normalize.sql");
    let sql = std::fs::read_to_string(path).unwrap();
    sqlx::raw_sql(AssertSqlSafe(sql))
        .execute(pool)
        .await
        .unwrap();
}

/// Inserts one `party_contact` row and returns its id.
async fn seed_contact(pool: &PgPool, party_id: i64, number: &str, nickname: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO party_contact (party_id, number, nickname) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(party_id)
    .bind(number)
    .bind(nickname)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Every `party_contact` row as `(id, party_id, number, nickname)` in id order.
async fn all_contacts(pool: &PgPool) -> Vec<(i64, i64, String, Option<String>)> {
    sqlx::query_as("SELECT id, party_id, number, nickname FROM party_contact ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn pg_contacts_add_plus_number_stored_normalized_and_found_by_jid_reader() {
    let Some(db) = test_db("contact_normalize").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let p = seed_party(&db.pool, "ACME", le).await;
    let core = ContactsCore::new(PgContactStore::new(db.pool.clone()));

    let c = core
        .add(
            &ctx(),
            p,
            NewContact {
                number: "+919800000001".into(),
                nickname: "Ravi".into(),
                source_msg_id: "msg-a".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(c.number, "919800000001");
    let stored: Vec<String> = sqlx::query_scalar("SELECT number FROM party_contact")
        .fetch_all(&db.pool)
        .await
        .unwrap();
    assert_eq!(stored, vec!["919800000001".to_owned()]);

    // A differently written form of the same number is the same contact.
    let err = core
        .add(
            &ctx(),
            p,
            NewContact {
                number: "91 98000-00001".into(),
                nickname: "Ravi 2".into(),
                source_msg_id: "msg-b".into(),
            },
        )
        .await
        .unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some(("number", "taken")));
    assert_eq!(rows_of(&db.pool, "party_contact", p).await, 1);

    let mut tx = read_only_tx(&db.pool).await;
    {
        let mut reader = PgJidReader::new(&mut tx);
        assert_eq!(
            reader.party_ids_for_number("919800000001").await,
            Ok(vec![p])
        );
    }
    tx.rollback().await.unwrap();
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_0231_normalizes_rows_collapses_collisions_and_is_idempotent() {
    let Some(db) = test_db("contact_0231").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let a = seed_party(&db.pool, "A", le).await.get();
    let b = seed_party(&db.pool, "B", le).await.get();
    let c = seed_party(&db.pool, "C", le).await.get();
    let a_low = seed_contact(&db.pool, a, "+919800000001", "A plus").await;
    let a_high = seed_contact(&db.pool, a, "919800000001", "A plain").await;
    let b_row = seed_contact(&db.pool, b, "+919800000002", "B plus").await;
    let c_bad = seed_contact(&db.pool, c, "+12", "C short").await;
    let c_ok = seed_contact(&db.pool, c, "919800000003", "C plain").await;
    assert!(a_low < a_high);

    apply_0231(&db.pool).await;
    let after = all_contacts(&db.pool).await;
    assert_eq!(
        after,
        vec![
            (a_low, a, "919800000001".into(), Some("A plus".into())),
            (b_row, b, "919800000002".into(), Some("B plus".into())),
            (c_bad, c, "+12".into(), Some("C short".into())),
            (c_ok, c, "919800000003".into(), Some("C plain".into())),
        ]
    );

    // A second run changes nothing.
    apply_0231(&db.pool).await;
    assert_eq!(all_contacts(&db.pool).await, after);
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_0231_keeps_lowest_id_when_three_forms_collide() {
    let Some(db) = test_db("contact_0231_three").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let a = seed_party(&db.pool, "A", le).await.get();
    let b = seed_party(&db.pool, "B", le).await.get();
    // The already-normalized row has the lowest id, and the same number under B is untouched.
    let first = seed_contact(&db.pool, a, "919800000001", "plain").await;
    seed_contact(&db.pool, a, "+91 98000-00001", "spaced").await;
    seed_contact(&db.pool, a, "+919800000001", "plus").await;
    let other = seed_contact(&db.pool, b, "919800000001", "B plain").await;

    apply_0231(&db.pool).await;
    assert_eq!(
        all_contacts(&db.pool).await,
        vec![
            (first, a, "919800000001".into(), Some("plain".into())),
            (other, b, "919800000001".into(), Some("B plain".into())),
        ]
    );
    db.drop_schema().await;
}
