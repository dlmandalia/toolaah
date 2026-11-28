#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! M14 `DocStore`: version N+1 of a doc over a content-addressed sha256 asset (U1.27).
//!
//! - 03-hld-modules §2 M14: `DocStore::add_version` and `DocStore::file`.
//! - ADR-016: bytes are stored once per sha256 as paced chunks, then a COMPLETE marker; the version
//!   transaction stores only the sha256 and needs a COMPLETE asset.
//! - ADR-005 item 4: vN+1 supersedes vN, vN stays stored and unmodified, vN+1 starts as DRAFT.
//! - 04-lld/01-budgets-core M14: chunk transactions of at most 64 KB at least 50 ms apart, incremental
//!   sha256, at most 2 uploads in flight, the version transaction in lock order.
//! - sql/0004: `asset`, `asset_chunk`, `doc`, `doc_version`.

mod storage;
mod store;

pub use storage::{
    AssetState, NewAsset, Storage, StorageFuture, VersionOutcome, VersionPlan, VersionWrite,
};
pub use store::{CHUNK_GAP, CHUNK_SIZE, DocStoreImpl, MAX_BYTES, MAX_UPLOADS};
