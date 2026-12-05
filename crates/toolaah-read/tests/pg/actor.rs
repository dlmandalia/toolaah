//! (b) The actor reads: `party_ids_for_number` and `dest_class` on the report transaction.

use toolaah_read::pending_delivery::{ReportStore, ReportTx};
use toolaah_read::pg::PgReportStore;

use crate::support::{seed_party, test_db};

#[tokio::test]
async fn pg_party_ids_for_number_and_dest_class() {
    let Some(db) = test_db("actor").await else {
        return;
    };
    let a = seed_party(&db.pool, "A").await;
    let b = seed_party(&db.pool, "B").await;
    for (p, n) in [
        (b, "919800000001"),
        (a, "919800000001"),
        (a, "919800000002"),
    ] {
        sqlx::query("INSERT INTO party_contact (party_id, number) VALUES ($1, $2)")
            .bind(p)
            .bind(n)
            .execute(&db.pool)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO dest_jid (jid, class, allowlist_version) VALUES ($1, $2, 1)")
        .bind("120363000000000001@g.us")
        .bind("lks_group")
        .execute(&db.pool)
        .await
        .unwrap();
    let store = PgReportStore::new(db.pool.clone());

    let mut tx = store.begin().await.unwrap();
    assert_eq!(
        tx.party_ids_for_number("919800000001").await.unwrap(),
        vec![a, b]
    );
    assert_eq!(
        tx.party_ids_for_number("919800000002").await.unwrap(),
        vec![a]
    );
    assert_eq!(
        tx.party_ids_for_number("919800000009").await.unwrap(),
        Vec::<i64>::new()
    );
    assert_eq!(
        tx.dest_class("120363000000000001@g.us").await.unwrap(),
        Some("lks_group".to_owned())
    );
    assert_eq!(
        tx.dest_class("120363000000000009@g.us").await.unwrap(),
        None
    );
    tx.commit().await.unwrap();

    db.drop_schema().await;
}
