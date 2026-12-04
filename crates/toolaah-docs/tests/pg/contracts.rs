//! Port contracts on a real database: `DocStoreImpl` over `PgStorage` as `Arc<dyn DocStore>`,
//! `PgSeries` as `Arc<dyn Series>`, and a hostile `fy` bound as data.

use std::sync::Arc;

use toolaah_docs::docstore::{CHUNK_SIZE, DocStoreImpl};
use toolaah_docs::pg::PgSeries;
use toolaah_ports::{DocKind, DocStore, ErrorCode, Series};
use toolaah_types::{DocId, IssuerId};

use crate::db;
use crate::support::{TestClock, code, payload};

#[tokio::test]
async fn docstore_contract_on_pg_storage() {
    let db = db!("docstore_contract");
    let store: Arc<dyn DocStore> = Arc::new(DocStoreImpl::new(db.storage(), TestClock::shared()));
    let doc = DocId::new(db.doc(0).await);

    let v1 = payload(CHUNK_SIZE * 2 + 100, 1);
    let first = store
        .add_version(doc, v1.clone(), 1, "{}".to_owned())
        .await
        .unwrap();
    assert_eq!(first.ver, 1);
    assert_eq!(store.file(doc, 1).await.unwrap(), v1);

    let v2 = payload(CHUNK_SIZE + 1, 2);
    let second = store
        .add_version(doc, v2.clone(), 1, "{}".to_owned())
        .await
        .unwrap();
    assert_eq!(second.ver, 2);
    assert_eq!(store.file(doc, 2).await.unwrap(), v2);
    assert_eq!(store.file(doc, 1).await.unwrap(), v1);
    assert_eq!(db.version_row(doc.get(), 1).await.state, "SUPERSEDED");
    assert_eq!(db.version_row(doc.get(), 2).await.state, "DRAFT");

    let r = store
        .add_version(DocId::new(doc.get() + 1000), v1, 1, "{}".to_owned())
        .await;
    assert_eq!(code(r), ErrorCode::NotFound);
    db.drop_schema().await;
}

#[tokio::test]
async fn series_contract_on_pg_series() {
    let db = db!("series_contract");
    let issuer = db.issuer().await;
    db.series(issuer, "DO", "2026-27", 78).await;
    let series: Arc<PgSeries> = Arc::new(PgSeries::new());
    let series: Arc<dyn Series> = series;
    let id = IssuerId::new(issuer);
    for (kind, fy, want) in [
        (DocKind::Do, "2026-27", 78),
        (DocKind::Do, "2026-27", 79),
        (DocKind::Proforma, "2026-27", 1),
        (DocKind::Proforma, "2026-27", 2),
    ] {
        let mut tx = db.tx().await;
        assert_eq!(series.next(&mut tx, id, kind, fy).await.unwrap(), want);
        tx.commit().await.unwrap();
    }
    assert_eq!(
        db.series_row(issuer, "DO", "2026-27").await.map(|r| r.0),
        Some(80)
    );
    assert_eq!(
        db.series_row(issuer, "PROFORMA", "2026-27")
            .await
            .map(|r| r.0),
        Some(3)
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn series_fy_is_bound_as_data() {
    let db = db!("series_injection");
    let issuer = db.issuer().await;
    let series: Arc<dyn Series> = Arc::new(PgSeries::new());
    let id = IssuerId::new(issuer);
    let fy = "'; DROP TABLE series; --";
    for want in [1, 2] {
        let mut tx = db.tx().await;
        assert_eq!(
            series.next(&mut tx, id, DocKind::Do, fy).await.unwrap(),
            want
        );
        tx.commit().await.unwrap();
    }
    let exists: bool = sqlx::query_scalar("select to_regclass('series') is not null")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    assert!(exists);
    assert_eq!(db.series_row(issuer, "DO", fy).await.map(|r| r.0), Some(3));
    db.drop_schema().await;
}
