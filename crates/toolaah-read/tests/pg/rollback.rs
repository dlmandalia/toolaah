//! (e) A `PgReportTx` dropped without `commit` rolls back and frees its connection: on a
//! one-connection pool the next `begin` and `report_rows` succeed.

use toolaah_read::pending_delivery::{ReportStore, ReportTx};
use toolaah_read::pg::PgReportStore;

use crate::support::{seed_report, test_db};

#[tokio::test]
async fn pg_dropped_report_tx_rolls_back_and_frees_the_connection() {
    let Some(db) = test_db("rollback").await else {
        return;
    };
    seed_report(&db.pool).await;
    let pool = db.pool(1).await;
    let store = PgReportStore::new(pool.clone());

    let mut tx = store.begin().await.unwrap();
    let first = tx.report_rows(None).await.unwrap();
    drop(tx);

    // Dropped mid-transaction, twice: no commit, nothing held.
    let mut tx = store.begin().await.unwrap();
    assert_eq!(
        tx.party_ids_for_number("919800000001").await.unwrap(),
        Vec::<i64>::new()
    );
    drop(tx);

    let mut tx = store.begin().await.unwrap();
    assert_eq!(tx.report_rows(None).await.unwrap(), first);
    tx.commit().await.unwrap();

    pool.close().await;
    db.drop_schema().await;
}
