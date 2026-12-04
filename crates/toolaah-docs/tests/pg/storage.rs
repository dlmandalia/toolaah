//! `PgStorage`: every `Storage` method on the happy path, its conflict path and the empty case.

use std::sync::{Arc, Mutex};

use toolaah_docs::docstore::{AssetState, NewAsset, VersionOutcome, VersionPlan, VersionWrite};
use toolaah_ports::{DocState, ErrorCode};
use toolaah_types::{DocId, DocVersionId};

use crate::db;
use crate::support::{Sha, code, sha};

const PDF: &str = "application/pdf";
const BIN: &str = "application/octet-stream";

fn write(ver: i32, supersedes_ver: Option<i32>, asset: Sha) -> VersionWrite {
    VersionWrite {
        ver,
        state: DocState::Draft,
        supersedes_ver,
        asset_sha256: asset,
        template_ver: 3,
        snapshot: "{\"trade\": 7}".to_owned(),
    }
}

/// A plan that records the `current_ver` it was called with and returns `w`.
fn plan<'a>(seen: &'a Mutex<Vec<i32>>, w: VersionWrite) -> VersionPlan<'a> {
    Box::new(move |current| {
        seen.lock().unwrap().push(current);
        w
    })
}

#[tokio::test]
async fn current_ver_seeded_and_unknown() {
    let db = db!("current_ver");
    let s = db.storage();
    let doc = db.doc(2).await;
    assert_eq!(s.current_ver(DocId::new(doc)).await.unwrap(), Some(2));
    assert_eq!(s.current_ver(DocId::new(doc + 1000)).await.unwrap(), None);
    db.drop_schema().await;
}

#[tokio::test]
async fn asset_state_uploading_complete_unknown() {
    let db = db!("asset_state");
    let s = db.storage();
    let (up, done) = (sha(b"up"), sha(b"done"));
    db.asset(up, 2, 1, BIN, "UPLOADING").await;
    db.asset(done, 4, 1, BIN, "COMPLETE").await;
    assert_eq!(
        s.asset_state(up).await.unwrap(),
        Some(AssetState::Uploading)
    );
    assert_eq!(
        s.asset_state(done).await.unwrap(),
        Some(AssetState::Complete)
    );
    assert_eq!(s.asset_state(sha(b"none")).await.unwrap(), None);
    db.drop_schema().await;
}

#[tokio::test]
async fn upsert_asset_inserts_uploading() {
    let db = db!("upsert_insert");
    let a = sha(b"new");
    db.storage()
        .upsert_asset(NewAsset {
            sha256: a,
            size: 10,
            chunks: 1,
            mime: PDF,
        })
        .await
        .unwrap();
    let row = db.asset_row(a).await.unwrap();
    assert_eq!(
        (
            row.size,
            row.chunks,
            row.mime.as_str(),
            row.state.as_str(),
            row.version
        ),
        (10, 1, PDF, "UPLOADING", 1)
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn upsert_asset_resets_uploading_row() {
    let db = db!("upsert_reset");
    let a = sha(b"reset");
    db.asset(a, 10, 1, PDF, "UPLOADING").await;
    db.storage()
        .upsert_asset(NewAsset {
            sha256: a,
            size: 70_000,
            chunks: 2,
            mime: BIN,
        })
        .await
        .unwrap();
    let row = db.asset_row(a).await.unwrap();
    assert_eq!(
        (
            row.size,
            row.chunks,
            row.mime.as_str(),
            row.state.as_str(),
            row.version
        ),
        (70_000, 2, BIN, "UPLOADING", 2)
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn upsert_asset_leaves_complete_row() {
    let db = db!("upsert_complete");
    let a = sha(b"complete");
    db.asset(a, 10, 1, PDF, "COMPLETE").await;
    let before = db.asset_row(a).await.unwrap();
    db.storage()
        .upsert_asset(NewAsset {
            sha256: a,
            size: 70_000,
            chunks: 2,
            mime: BIN,
        })
        .await
        .unwrap();
    assert_eq!(db.asset_row(a).await.unwrap(), before);
    db.drop_schema().await;
}

#[tokio::test]
async fn write_chunk_writes_and_rewrites() {
    let db = db!("write_chunk");
    let s = db.storage();
    let a = sha(b"chunked");
    db.asset(a, 3, 1, BIN, "UPLOADING").await;
    s.write_chunk(a, 0, vec![1, 2, 3]).await.unwrap();
    assert_eq!(db.chunk_row(a, 0).await, Some((vec![1, 2, 3], 1)));
    s.write_chunk(a, 0, vec![4, 5]).await.unwrap();
    assert_eq!(db.chunk_row(a, 0).await, Some((vec![4, 5], 2)));
    db.drop_schema().await;
}

#[tokio::test]
async fn write_chunk_without_asset_is_internal() {
    let db = db!("write_chunk_orphan");
    let a = sha(b"orphan");
    let r = db.storage().write_chunk(a, 0, vec![1]).await;
    assert_eq!(code(r), ErrorCode::Internal);
    assert_eq!(db.chunk_row(a, 0).await, None);
    db.drop_schema().await;
}

#[tokio::test]
async fn mark_complete_with_every_chunk() {
    let db = db!("mark_complete");
    let a = sha(b"whole");
    db.asset(a, 4, 2, BIN, "UPLOADING").await;
    db.chunk(a, 0, &[1, 2]).await;
    db.chunk(a, 1, &[3, 4]).await;
    db.storage().mark_complete(a).await.unwrap();
    let row = db.asset_row(a).await.unwrap();
    assert_eq!((row.state.as_str(), row.version), ("COMPLETE", 2));
    db.drop_schema().await;
}

#[tokio::test]
async fn mark_complete_missing_chunk_or_asset_is_internal() {
    let db = db!("mark_complete_missing");
    let s = db.storage();
    let a = sha(b"partial");
    db.asset(a, 4, 2, BIN, "UPLOADING").await;
    db.chunk(a, 0, &[1, 2]).await;
    let before = db.asset_row(a).await.unwrap();
    assert_eq!(code(s.mark_complete(a).await), ErrorCode::Internal);
    assert_eq!(db.asset_row(a).await.unwrap(), before);
    let unknown = sha(b"unknown");
    assert_eq!(code(s.mark_complete(unknown).await), ErrorCode::Internal);
    assert_eq!(db.asset_row(unknown).await, None);
    db.drop_schema().await;
}

#[tokio::test]
async fn version_tx_first_version() {
    let db = db!("version_first");
    let a = sha(b"v1");
    db.asset(a, 2, 1, PDF, "COMPLETE").await;
    let doc = db.doc(0).await;
    let seen = Mutex::new(Vec::new());
    let out = db
        .storage()
        .version_tx(DocId::new(doc), plan(&seen, write(1, None, a)))
        .await
        .unwrap();
    let row = db.version_row(doc, 1).await;
    assert_eq!(
        out,
        VersionOutcome::Inserted {
            id: DocVersionId::new(row.id),
            ver: 1
        }
    );
    assert_eq!(*seen.lock().unwrap(), vec![0]);
    assert_eq!(row.asset_sha256, a.to_vec());
    assert_eq!(row.state, "DRAFT");
    assert_eq!(row.template_ver, 3);
    assert_eq!(row.snapshot, "{\"trade\": 7}");
    assert_eq!(row.supersedes_ver, None);
    assert_eq!(db.doc_row(doc).await, (1, 2));
    db.drop_schema().await;
}

#[tokio::test]
async fn version_tx_second_version_supersedes_first() {
    let db = db!("version_second");
    let (a1, a2) = (sha(b"v1"), sha(b"v2"));
    db.asset(a1, 2, 1, PDF, "COMPLETE").await;
    db.asset(a2, 2, 1, PDF, "COMPLETE").await;
    let doc = db.doc(1).await;
    db.version(doc, 1, a1, "ISSUED").await;
    let old = db.version_row(doc, 1).await;
    let seen = Mutex::new(Vec::new());
    let out = db
        .storage()
        .version_tx(DocId::new(doc), plan(&seen, write(2, Some(1), a2)))
        .await
        .unwrap();
    let new = db.version_row(doc, 2).await;
    assert_eq!(
        out,
        VersionOutcome::Inserted {
            id: DocVersionId::new(new.id),
            ver: 2
        }
    );
    assert_eq!(*seen.lock().unwrap(), vec![1]);
    assert_eq!(new.supersedes_ver, Some(1));
    let after = db.version_row(doc, 1).await;
    assert_eq!(after.state, "SUPERSEDED");
    assert_eq!(after.version, old.version + 1);
    assert_eq!(
        (
            after.id,
            &after.asset_sha256,
            after.template_ver,
            &after.snapshot,
            after.supersedes_ver
        ),
        (
            old.id,
            &old.asset_sha256,
            old.template_ver,
            &old.snapshot,
            old.supersedes_ver
        )
    );
    assert_eq!(db.doc_row(doc).await, (2, 2));
    db.drop_schema().await;
}

#[tokio::test]
async fn version_tx_existing_ver_is_clash() {
    let db = db!("version_clash");
    let a = sha(b"v1");
    db.asset(a, 2, 1, PDF, "COMPLETE").await;
    let doc = db.doc(1).await;
    db.version(doc, 1, a, "DRAFT").await;
    let (count, row) = (db.version_count().await, db.doc_row(doc).await);
    let seen = Mutex::new(Vec::new());
    let out = db
        .storage()
        .version_tx(DocId::new(doc), plan(&seen, write(1, None, a)))
        .await;
    assert_eq!(out.unwrap(), VersionOutcome::Clash);
    assert_eq!(db.version_count().await, count);
    assert_eq!(db.doc_row(doc).await, row);
    assert_eq!(db.version_row(doc, 1).await.state, "DRAFT");
    db.drop_schema().await;
}

#[tokio::test]
async fn version_tx_unknown_doc_is_not_found() {
    let db = db!("version_no_doc");
    let a = sha(b"v1");
    db.asset(a, 2, 1, PDF, "COMPLETE").await;
    let doc = db.doc(0).await;
    let seen = Mutex::new(Vec::new());
    let r = db
        .storage()
        .version_tx(DocId::new(doc + 1000), plan(&seen, write(1, None, a)))
        .await;
    assert_eq!(code(r), ErrorCode::NotFound);
    assert!(seen.lock().unwrap().is_empty());
    assert_eq!(db.version_count().await, 0);
    assert_eq!(db.doc_row(doc).await, (0, 1));
    db.drop_schema().await;
}

#[tokio::test]
async fn version_tx_asset_not_complete_is_internal() {
    let db = db!("version_uploading");
    let a = sha(b"uploading");
    db.asset(a, 2, 1, PDF, "UPLOADING").await;
    let doc = db.doc(0).await;
    let seen = Mutex::new(Vec::new());
    let r = db
        .storage()
        .version_tx(DocId::new(doc), plan(&seen, write(1, None, a)))
        .await;
    assert_eq!(code(r), ErrorCode::Internal);
    assert_eq!(db.version_count().await, 0);
    assert_eq!(db.doc_row(doc).await, (0, 1));
    db.drop_schema().await;
}

#[tokio::test]
async fn version_tx_missing_supersedes_row_is_internal() {
    let db = db!("version_no_supersedes");
    let a = sha(b"v1");
    db.asset(a, 2, 1, PDF, "COMPLETE").await;
    let doc = db.doc(0).await;
    let seen = Mutex::new(Vec::new());
    let r = db
        .storage()
        .version_tx(DocId::new(doc), plan(&seen, write(1, Some(7), a)))
        .await;
    assert_eq!(code(r), ErrorCode::Internal);
    assert_eq!(db.version_count().await, 0);
    assert_eq!(db.doc_row(doc).await, (0, 1));
    db.drop_schema().await;
}

#[tokio::test]
async fn version_sha_hit_unknown_ver_unknown_doc() {
    let db = db!("version_sha");
    let s = db.storage();
    let a = sha(b"v1");
    db.asset(a, 2, 1, PDF, "COMPLETE").await;
    let doc = db.doc(1).await;
    db.version(doc, 1, a, "DRAFT").await;
    assert_eq!(s.version_sha(DocId::new(doc), 1).await.unwrap(), Some(a));
    assert_eq!(s.version_sha(DocId::new(doc), 2).await.unwrap(), None);
    assert_eq!(
        s.version_sha(DocId::new(doc + 1000), 1).await.unwrap(),
        None
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn chunks_every_row_or_empty() {
    let db = db!("chunks");
    let s = db.storage();
    let a = sha(b"three");
    db.asset(a, 6, 3, BIN, "COMPLETE").await;
    for (seq, bytes) in [(2, [5u8, 6]), (0, [1, 2]), (1, [3, 4])] {
        db.chunk(a, seq, &bytes).await;
    }
    let mut got = s.chunks(a).await.unwrap();
    got.sort_by_key(|(seq, _)| *seq);
    assert_eq!(got, vec![(0, vec![1, 2]), (1, vec![3, 4]), (2, vec![5, 6])]);
    assert!(s.chunks(sha(b"none")).await.unwrap().is_empty());
    db.drop_schema().await;
}

#[test]
fn pg_storage_is_a_storage() {
    fn coerce(s: Arc<toolaah_docs::pg::PgStorage>) -> Arc<dyn toolaah_docs::docstore::Storage> {
        s
    }
    let _ = coerce;
}
