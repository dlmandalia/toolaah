//! Crate-local storage seam for `DocStoreImpl`: thin row-level operations on sql/0004 `asset`,
//! `asset_chunk`, `doc` and `doc_version`. Version arithmetic, the supersede rule, pacing, size checks
//! and error mapping live in `DocStoreImpl`, never here (ADR-016; 04-lld/01-budgets-core M14).

use std::future::Future;
use std::pin::Pin;

use toolaah_ports::{DocState, Error};
use toolaah_types::{DocId, DocVersionId};

/// Boxed `Send` future every seam operation returns, so the seam stays object-safe for `Arc<dyn Storage>`.
pub type StorageFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

/// Builds the version row from the locked `doc.current_ver`; runs inside the version transaction.
pub type VersionPlan<'a> = Box<dyn FnOnce(i32) -> VersionWrite + Send + 'a>;

/// `asset.state` (sql/0004 `asset`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetState {
    /// `UPLOADING`: chunks are still being written (ADR-016).
    Uploading,
    /// `COMPLETE`: every chunk is stored; versions may reference it (ADR-016).
    Complete,
}

/// An `asset` row to create or reset to `UPLOADING` (sql/0004 `asset`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewAsset {
    /// `sha256` primary key.
    pub sha256: [u8; 32],
    /// `size` in bytes, at most 10 485 760.
    pub size: i32,
    /// `chunks`, the number of `asset_chunk` rows that make the asset.
    pub chunks: i32,
    /// `mime`.
    pub mime: &'static str,
}

/// The `doc_version` row a version transaction writes (sql/0004 `doc_version`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionWrite {
    /// `ver`; also the new `doc.current_ver`.
    pub ver: i32,
    /// `state` of the new row.
    pub state: DocState,
    /// `supersedes_ver`; when set, that version's `state` becomes `SUPERSEDED` and nothing else on it changes.
    pub supersedes_ver: Option<i32>,
    /// `asset_sha256`; the asset must be `COMPLETE`.
    pub asset_sha256: [u8; 32],
    /// `template_ver`.
    pub template_ver: i32,
    /// `snapshot` (jsonb).
    pub snapshot: String,
}

/// What a version transaction did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersionOutcome {
    /// Committed: the new row's id and `ver`.
    Inserted {
        /// `doc_version.id`.
        id: DocVersionId,
        /// `doc_version.ver`.
        ver: i32,
    },
    /// `unique (doc_id, ver)` clashed; rolled back with no change.
    Clash,
}

/// Row-level storage for M14; each method is its own transaction (sql/0004; contracts/sql/lock_order.txt).
pub trait Storage: Send + Sync {
    /// `doc.current_ver`, or `None` when the doc does not exist.
    fn current_ver(&self, doc_id: DocId) -> StorageFuture<'_, Option<i32>>;
    /// `asset.state`, or `None` when no asset has that sha256.
    fn asset_state(&self, sha256: [u8; 32]) -> StorageFuture<'_, Option<AssetState>>;
    /// Inserts the asset as `UPLOADING`, or resets an existing `UPLOADING` row to these values.
    fn upsert_asset(&self, asset: NewAsset) -> StorageFuture<'_, ()>;
    /// Writes one `asset_chunk` row (at most 65 536 bytes) in its own transaction.
    fn write_chunk(&self, sha256: [u8; 32], seq: i32, bytes: Vec<u8>) -> StorageFuture<'_, ()>;
    /// Sets `asset.state = COMPLETE`.
    fn mark_complete(&self, sha256: [u8; 32]) -> StorageFuture<'_, ()>;
    /// Locks the `doc` row, calls `plan` with its `current_ver`, inserts the planned `doc_version`, marks
    /// `supersedes_ver` (if any) `SUPERSEDED` and sets `doc.current_ver`, all in one transaction that
    /// commits fully or not at all (lock order `doc -> doc_version`).
    fn version_tx<'a>(
        &'a self,
        doc_id: DocId,
        plan: VersionPlan<'a>,
    ) -> StorageFuture<'a, VersionOutcome>;
    /// `doc_version.asset_sha256` for `(doc_id, ver)`, or `None` when there is no such version.
    fn version_sha(&self, doc_id: DocId, ver: i32) -> StorageFuture<'_, Option<[u8; 32]>>;
    /// Every `asset_chunk` of the asset as `(seq, bytes)`, in any order.
    fn chunks(&self, sha256: [u8; 32]) -> StorageFuture<'_, Vec<(i32, Vec<u8>)>>;
}
