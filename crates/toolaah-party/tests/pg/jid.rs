//! `PgJidReader`: `party_ids_for_number` and `dest_class` on the caller's READ ONLY REPEATABLE READ
//! transaction.

use sqlx::{PgPool, Postgres, Transaction};
use toolaah_party::jid_lookup::JidReader;
use toolaah_party::pg::PgJidReader;
use toolaah_types::PartyId;

use crate::{seed_le, seed_party, test_db};

/// The caller's transaction shape for the report query (jid_lookup module doc, m2).
async fn read_only_tx(pool: &PgPool) -> Transaction<'static, Postgres> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx
}

/// Whether `tx` is still the open read-only transaction the test began.
async fn still_read_only(tx: &mut Transaction<'static, Postgres>) -> bool {
    let ro: String = sqlx::query_scalar("SELECT current_setting('transaction_read_only')")
        .fetch_one(&mut **tx)
        .await
        .unwrap();
    ro == "on"
}

#[tokio::test]
async fn pg_party_ids_for_number_distinct_in_id_order() {
    let Some(db) = test_db("jid_parties").await else {
        return;
    };
    let le = seed_le(&db.pool, "own").await;
    let a = seed_party(&db.pool, "A", le).await;
    let b = seed_party(&db.pool, "B", le).await;
    for (p, n) in [
        (b, "919800000001"),
        (a, "919800000001"),
        (a, "919800000002"),
    ] {
        sqlx::query("INSERT INTO party_contact (party_id, number) VALUES ($1, $2)")
            .bind(p.get())
            .bind(n)
            .execute(&db.pool)
            .await
            .unwrap();
    }
    let mut tx = read_only_tx(&db.pool).await;

    {
        let mut reader = PgJidReader::new(&mut tx);
        assert_eq!(
            reader.party_ids_for_number("919800000001").await,
            Ok(vec![a, b])
        );
        assert_eq!(
            reader.party_ids_for_number("919800000002").await,
            Ok(vec![a])
        );
        assert_eq!(
            reader.party_ids_for_number("919800000009").await,
            Ok(Vec::<PartyId>::new())
        );
    }

    // The reader never commits or rolls back: the caller's transaction is still open.
    assert!(still_read_only(&mut tx).await);
    tx.rollback().await.unwrap();
    db.drop_schema().await;
}

#[tokio::test]
async fn pg_dest_class_listed_and_unlisted() {
    let Some(db) = test_db("jid_dest_class").await else {
        return;
    };
    // Fixture: contracts/sql/0207_dest_jid_banner.sql is not on main, so this test creates
    // `dest_jid` in its own schema with the DDL of 04-lld/09-delta-v048-data.md §1
    // (evidence/U2.00a/defects.md (a)).
    sqlx::query(
        "CREATE TABLE dest_jid (\
           jid text PRIMARY KEY, \
           class text NOT NULL CHECK (class IN ('lks_group','dipen_admin')), \
           allowlist_version int NOT NULL CHECK (allowlist_version >= 1))",
    )
    .execute(&db.pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO dest_jid (jid, class, allowlist_version) VALUES ($1, $2, 1)")
        .bind("120363000000000001@g.us")
        .bind("lks_group")
        .execute(&db.pool)
        .await
        .unwrap();
    let mut tx = read_only_tx(&db.pool).await;

    {
        let mut reader = PgJidReader::new(&mut tx);
        assert_eq!(
            reader.dest_class("120363000000000001@g.us").await,
            Ok(Some("lks_group".to_owned()))
        );
        assert_eq!(reader.dest_class("120363000000000009@g.us").await, Ok(None));
    }

    assert!(still_read_only(&mut tx).await);
    tx.rollback().await.unwrap();
    db.drop_schema().await;
}
