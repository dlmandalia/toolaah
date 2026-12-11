//! `PgApproveStore` through the test `Tx`: lock and read, mark issued, stale version.

use toolaah_do::approve::{ApproveStore, DoRow};
use toolaah_do::pg::PgApproveStore;
use toolaah_ports::{DocKind, DocState, ErrorCode};
use toolaah_types::{DocId, Version};

use crate::adapters::begin;
use crate::harness::test_db;

#[tokio::test]
async fn lock_and_read_none_for_unknown_id() {
    let Some(db) = test_db("lock_none").await else {
        return;
    };
    let store = PgApproveStore::new();
    let mut tx = begin(&db.pool).await;
    assert_eq!(store.lock_and_read(&mut tx, DocId::new(42)).await.unwrap(), None);
    drop(tx);
    db.drop_schema().await;
}

#[tokio::test]
async fn lock_and_read_maps_kind_and_state() {
    let Some(db) = test_db("lock_read").await else {
        return;
    };
    let proforma = db.seed_doc("PROFORMA", "SENT").await;
    let draft = db.seed_doc("DO", "DRAFT").await;
    let store = PgApproveStore::new();
    let mut tx = begin(&db.pool).await;
    assert_eq!(
        store
            .lock_and_read(&mut tx, DocId::new(proforma))
            .await
            .unwrap(),
        Some(DoRow {
            kind: DocKind::Proforma,
            state: DocState::Sent,
            current_ver: 1,
            version: Version::new(1),
        })
    );
    assert_eq!(
        store.lock_and_read(&mut tx, DocId::new(draft)).await.unwrap(),
        Some(DoRow {
            kind: DocKind::Do,
            state: DocState::Draft,
            current_ver: 1,
            version: Version::new(1),
        })
    );
    drop(tx);
    db.drop_schema().await;
}

#[tokio::test]
async fn mark_issued_bumps_version_and_issues_current() {
    let Some(db) = test_db("mark").await else {
        return;
    };
    let draft = db.seed_doc("DO", "DRAFT").await;
    let store = PgApproveStore::new();
    let mut tx = begin(&db.pool).await;
    let row = store
        .lock_and_read(&mut tx, DocId::new(draft))
        .await
        .unwrap()
        .unwrap();
    let v = store
        .mark_issued(&mut tx, DocId::new(draft), row.version)
        .await
        .unwrap();
    assert_eq!(v, Version::new(2));
    tx.commit().await.unwrap();
    assert_eq!(db.doc_versions().await, vec![(draft, 2)]);
    assert_eq!(db.version_state(draft, 1).await, "ISSUED");
    db.drop_schema().await;
}

#[tokio::test]
async fn mark_issued_version_stale_writes_nothing() {
    let Some(db) = test_db("mark_stale").await else {
        return;
    };
    let draft = db.seed_doc("DO", "DRAFT").await;
    let before = db.snapshot().await;
    let store = PgApproveStore::new();
    let mut tx = begin(&db.pool).await;
    let err = store
        .mark_issued(&mut tx, DocId::new(draft), Version::new(5))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    drop(tx);
    assert_eq!(db.snapshot().await, before);
    assert_eq!(db.version_state(draft, 1).await, "DRAFT");
    db.drop_schema().await;
}
