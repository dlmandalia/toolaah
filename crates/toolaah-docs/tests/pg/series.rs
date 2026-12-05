//! `PgSeriesStore`: every `SeriesStore` method in the caller's `Tx`, which it never commits.

use toolaah_docs::pg::PgSeriesStore;
use toolaah_docs::series::SeriesStore;
use toolaah_ports::{DocKind, Error, ErrorCode, MockTx, Tx};
use toolaah_types::IssuerId;

use crate::db;
use crate::support::code;

const FY: &str = "2026-27";

#[tokio::test]
async fn lock_next_no_seeded_and_missing() {
    let db = db!("lock_next_no");
    let issuer = db.issuer().await;
    db.series(issuer, "DO", FY, 78).await;
    let store = PgSeriesStore::new();
    let mut tx = db.tx().await;
    let id = IssuerId::new(issuer);
    assert_eq!(
        store
            .lock_next_no(&mut tx, id, DocKind::Do, FY)
            .await
            .unwrap(),
        Some(78)
    );
    assert_eq!(
        store
            .lock_next_no(&mut tx, id, DocKind::Proforma, FY)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        store
            .lock_next_no(&mut tx, id, DocKind::Do, "2027-28")
            .await
            .unwrap(),
        None
    );
    drop(tx);
    db.drop_schema().await;
}

#[tokio::test]
async fn insert_row_new_key() {
    let db = db!("insert_row");
    let issuer = db.issuer().await;
    let store = PgSeriesStore::new();
    let mut tx = db.tx().await;
    let id = IssuerId::new(issuer);
    store
        .insert_row(&mut tx, id, DocKind::Allotment, FY, 2)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(db.series_row(issuer, "ALLOTMENT", FY).await, Some((2, 1)));
    db.drop_schema().await;
}

#[tokio::test]
async fn insert_row_existing_key_is_series_conflict() {
    let db = db!("insert_row_dup");
    let issuer = db.issuer().await;
    db.series(issuer, "DO", FY, 78).await;
    let store = PgSeriesStore::new();
    let mut tx = db.tx().await;
    let r = store
        .insert_row(&mut tx, IssuerId::new(issuer), DocKind::Do, FY, 2)
        .await;
    assert_eq!(code(r), ErrorCode::SeriesConflict);
    // The conflict leaves the txn usable and the row as it was.
    tx.commit().await.unwrap();
    assert_eq!(db.series_row(issuer, "DO", FY).await, Some((78, 1)));
    assert_eq!(db.series_count().await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn write_next_no_updates_value() {
    let db = db!("write_next_no");
    let issuer = db.issuer().await;
    db.series(issuer, "PACKING_LIST", FY, 78).await;
    let store = PgSeriesStore::new();
    let mut tx = db.tx().await;
    let id = IssuerId::new(issuer);
    store
        .lock_next_no(&mut tx, id, DocKind::PackingList, FY)
        .await
        .unwrap();
    store
        .write_next_no(&mut tx, id, DocKind::PackingList, FY, 79)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        db.series_row(issuer, "PACKING_LIST", FY).await,
        Some((79, 2))
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn write_next_no_missing_key_is_internal() {
    let db = db!("write_next_no_missing");
    let issuer = db.issuer().await;
    let store = PgSeriesStore::new();
    let mut tx = db.tx().await;
    let r = store
        .write_next_no(
            &mut tx,
            IssuerId::new(issuer),
            DocKind::AuthorityLetter,
            FY,
            5,
        )
        .await;
    assert_eq!(code(r), ErrorCode::Internal);
    drop(tx);
    assert_eq!(db.series_count().await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn series_calls_never_commit() {
    let db = db!("series_no_commit");
    let issuer = db.issuer().await;
    db.series(issuer, "DO", FY, 78).await;
    let store = PgSeriesStore::new();
    let id = IssuerId::new(issuer);
    let mut tx = db.tx().await;
    store
        .lock_next_no(&mut tx, id, DocKind::Do, FY)
        .await
        .unwrap();
    store
        .write_next_no(&mut tx, id, DocKind::Do, FY, 79)
        .await
        .unwrap();
    store
        .insert_row(&mut tx, id, DocKind::Proforma, FY, 2)
        .await
        .unwrap();
    drop(tx);
    assert_eq!(db.series_row(issuer, "DO", FY).await, Some((78, 1)));
    assert_eq!(db.series_row(issuer, "PROFORMA", FY).await, None);
    assert_eq!(db.series_count().await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn tx_errors_are_returned_unchanged() {
    let busy = Error::new(ErrorCode::Busy, "lock timeout");
    let mut mock = MockTx::new();
    let e = busy.clone();
    mock.expect_fetch_i64()
        .returning(move |_, _| Err(e.clone()));
    let e = busy.clone();
    mock.expect_execute().returning(move |_, _| Err(e.clone()));
    mock.expect_commit().never();
    let mut tx: Box<dyn Tx> = Box::new(mock);
    let store = PgSeriesStore::new();
    let id = IssuerId::new(1);
    assert_eq!(
        store.lock_next_no(&mut tx, id, DocKind::Do, FY).await,
        Err(busy.clone())
    );
    assert_eq!(
        store.insert_row(&mut tx, id, DocKind::Do, FY, 2).await,
        Err(busy.clone())
    );
    assert_eq!(
        store.write_next_no(&mut tx, id, DocKind::Do, FY, 2).await,
        Err(busy)
    );
}

#[tokio::test]
async fn lock_next_no_outside_i32_is_internal() {
    let mut mock = MockTx::new();
    mock.expect_fetch_i64()
        .returning(|_, _| Ok(Some(i64::from(i32::MAX) + 1)));
    let mut tx: Box<dyn Tx> = Box::new(mock);
    let r = PgSeriesStore::new()
        .lock_next_no(&mut tx, IssuerId::new(1), DocKind::Do, FY)
        .await;
    assert_eq!(code(r), ErrorCode::Internal);
}
