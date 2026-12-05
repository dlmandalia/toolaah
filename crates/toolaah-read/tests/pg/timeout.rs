//! (d) The 2 s `SET LOCAL statement_timeout`: a report blocked by an `ACCESS EXCLUSIVE` lock on
//! `trade` is 57014, `StoreError::StatementTimeout`, and 3007 with one audit through
//! `PendingDelivery::http`. (e) The timed-out transactions, dropped uncommitted, leave a
//! one-connection pool usable.

use std::time::Duration;

use sqlx::Connection;
use tokio::time::Instant;
use toolaah_read::pending_delivery::{
    Entry, PendingDelivery, ReportError, ReportStore, ReportTx, StoreError,
};
use toolaah_read::pg::PgReportStore;

use crate::support::{Audits, seed_report, test_db};

const AT_LEAST: Duration = Duration::from_millis(1500);
const UNDER: Duration = Duration::from_secs(5);

#[tokio::test]
async fn pg_statement_timeout_is_57014_and_3007() {
    let Some(db) = test_db("timeout").await else {
        return;
    };
    seed_report(&db.pool).await;
    let pool = db.pool(1).await;
    let store = PgReportStore::new(pool.clone());

    // Another session holds the table lock in an open transaction.
    let mut holder = db.conn().await;
    let mut lock = holder.begin().await.unwrap();
    sqlx::query("LOCK TABLE trade IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *lock)
        .await
        .unwrap();

    let mut tx = store.begin().await.unwrap();
    let start = Instant::now();
    let res = tx.report_rows(None).await;
    let took = start.elapsed();
    assert!(matches!(res, Err(StoreError::StatementTimeout)), "{res:?}");
    assert!(took >= AT_LEAST && took < UNDER, "{took:?}");
    // (e) Dropped without commit, on the pool's only connection.
    drop(tx);

    let audits = Audits::default();
    let service = PendingDelivery::new(PgReportStore::new(pool.clone()), audits.clone());
    let start = Instant::now();
    let res = service.http("", &[], b"").await;
    let took = start.elapsed();
    assert!(matches!(res, Err(ReportError::Timeout)), "{res:?}");
    assert_eq!(res.err().map(|e| e.code_num()), Some(3007));
    assert!(took >= AT_LEAST && took < UNDER, "{took:?}");
    assert_eq!(*audits.0.lock().unwrap(), vec![(Entry::Http, 3007)]);

    lock.rollback().await.unwrap();

    // (e) Both timed-out transactions rolled back: the one connection serves a new report.
    let mut tx = store.begin().await.unwrap();
    let rows = tx.report_rows(None).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(rows.len(), 12);
    let body = service.http("", &[], b"").await.unwrap();
    assert!(!body.is_empty());
    assert_eq!(audits.0.lock().unwrap().len(), 1);

    pool.close().await;
    holder.close().await.unwrap();
    db.drop_schema().await;
}
