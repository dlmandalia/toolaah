//! (c) One `PgReportTx` reads one REPEATABLE READ snapshot: a trade committed elsewhere after the
//! first read is not seen until a new transaction.

use toolaah_read::pending_delivery::{ReportStore, ReportTx};
use toolaah_read::pg::PgReportStore;

use crate::support::{NewTrade, commodity, seed_party, seed_trade, test_db};

#[tokio::test]
async fn pg_report_tx_reads_one_snapshot() {
    let Some(db) = test_db("snapshot").await else {
        return;
    };
    let a = seed_party(&db.pool, "A").await;
    let silver = commodity(&db.pool, "silver").await;
    let trade = |serial, reference| NewTrade {
        party: a,
        side: "buy",
        trade_type: "regular",
        commodity: silver,
        qty: 10_000,
        promised: Some("2026-12-10"),
        serial,
        reference,
        void: false,
    };
    seed_trade(&db.pool, trade(1, "T-1")).await;
    let store = PgReportStore::new(db.pool.clone());

    let mut tx = store.begin().await.unwrap();
    let first = tx.report_rows(None).await.unwrap();
    assert_eq!(first.last().map(|r| r.booked), Some(10_000));

    // Committed from another pool connection while `tx` is open.
    seed_trade(&db.pool, trade(2, "T-2")).await;
    let second = tx.report_rows(None).await.unwrap();
    assert_eq!(
        second, first,
        "the second read must see the first read's snapshot"
    );
    tx.commit().await.unwrap();

    let mut tx = store.begin().await.unwrap();
    let after = tx.report_rows(None).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(after.last().map(|r| r.booked), Some(20_000));

    db.drop_schema().await;
}
