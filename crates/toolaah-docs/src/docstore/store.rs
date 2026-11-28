//! `DocStoreImpl`: the M14 `DocStore` port over the crate-local `Storage` seam.
// The `Error` shape is fixed by 04-lld/00-error-codes §1, so result_large_err fires on every helper.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use sha2::{Digest, Sha256};
use toolaah_ports::{Clock, DocState, DocStore, DocVersion, Error, ErrorCode, Mono};
use toolaah_types::DocId;

use super::storage::{AssetState, NewAsset, Storage, VersionOutcome, VersionPlan, VersionWrite};

/// Minimum gap between chunk transactions (04-lld/01-budgets-core M14).
pub const CHUNK_GAP: Duration = Duration::from_millis(50);
/// Largest chunk, matching `asset_chunk.bytes` (sql/0004).
pub const CHUNK_SIZE: usize = 65_536;
/// Largest document, matching `asset.size` and `PAYLOAD_TOO_LARGE` (sql/0004; errors.toml 1004).
pub const MAX_BYTES: usize = 10_485_760;
/// Uploads one `DocStoreImpl` writes chunks for at once (04-lld/01-budgets-core M14).
pub const MAX_UPLOADS: usize = 2;

/// The M14 `DocStore` implementation; use it as `Arc<dyn DocStore>`.
pub struct DocStoreImpl {
    storage: Arc<dyn Storage>,
    clock: Arc<dyn Clock>,
    uploads: Uploads,
}

impl DocStoreImpl {
    /// Builds the store over a storage seam and the contract clock.
    pub fn new(storage: Arc<dyn Storage>, clock: Arc<dyn Clock>) -> DocStoreImpl {
        DocStoreImpl {
            storage,
            clock,
            uploads: Uploads::default(),
        }
    }

    /// `add_version`: size and doc checks, sha256, upload unless COMPLETE, then the version txn.
    async fn put(
        &self,
        doc_id: DocId,
        bytes: Vec<u8>,
        template_ver: i32,
        snapshot: String,
    ) -> Result<DocVersion, Error> {
        if bytes.len() > MAX_BYTES {
            return Err(Error::new(
                ErrorCode::PayloadTooLarge,
                "document is larger than 10 MB",
            ));
        }
        if self.storage.current_ver(doc_id).await?.is_none() {
            return Err(not_found("doc"));
        }
        let mut hasher = Sha256::new();
        for chunk in bytes.chunks(CHUNK_SIZE) {
            hasher.update(chunk);
        }
        let sha256: [u8; 32] = hasher.finalize().into();
        if self.storage.asset_state(sha256).await? != Some(AssetState::Complete) {
            self.upload(sha256, &bytes).await?;
        }
        let plan: VersionPlan<'_> = Box::new(move |current| VersionWrite {
            // At i32::MAX this repeats the current ver, which clashes and maps to SERIES_CONFLICT.
            ver: current.saturating_add(1),
            state: DocState::Draft,
            supersedes_ver: (current > 0).then_some(current),
            asset_sha256: sha256,
            template_ver,
            snapshot,
        });
        match self.storage.version_tx(doc_id, plan).await? {
            VersionOutcome::Inserted { id, ver } => {
                Ok(DocVersion::new(id, doc_id, ver, sha256, DocState::Draft))
            }
            VersionOutcome::Clash => Err(Error::new(
                ErrorCode::SeriesConflict,
                "doc version number already used",
            )),
        }
    }

    /// Writes the asset as UPLOADING, its chunks one transaction each `CHUNK_GAP` apart, then COMPLETE.
    async fn upload(&self, sha256: [u8; 32], bytes: &[u8]) -> Result<(), Error> {
        let _permit = self.uploads.acquire().await;
        // MAX_BYTES fits in i32, so the casts below cannot truncate.
        self.storage
            .upsert_asset(NewAsset {
                sha256,
                size: bytes.len() as i32,
                chunks: bytes.len().div_ceil(CHUNK_SIZE) as i32,
                mime: mime_for(bytes),
            })
            .await?;
        let mut last_commit: Option<Mono> = None;
        for (seq, chunk) in (0..).zip(bytes.chunks(CHUNK_SIZE)) {
            if let Some(prev) = last_commit {
                let due = Mono::from_duration(prev.as_duration().saturating_add(CHUNK_GAP));
                self.clock.sleep_until(due).await;
            }
            self.storage
                .write_chunk(sha256, seq, chunk.to_vec())
                .await?;
            last_commit = Some(self.clock.monotonic());
        }
        self.storage.mark_complete(sha256).await
    }

    /// `file`: the version's COMPLETE asset, chunks joined in `seq` order.
    async fn read(&self, doc_id: DocId, ver: i32) -> Result<Vec<u8>, Error> {
        if ver <= 0 {
            return Err(not_found("doc version"));
        }
        let Some(sha256) = self.storage.version_sha(doc_id, ver).await? else {
            return Err(not_found("doc version"));
        };
        if self.storage.asset_state(sha256).await? != Some(AssetState::Complete) {
            return Err(not_found("asset"));
        }
        let mut chunks = self.storage.chunks(sha256).await?;
        chunks.sort_by_key(|(seq, _)| *seq);
        Ok(chunks.into_iter().flat_map(|(_, part)| part).collect())
    }
}

fn not_found(what: &'static str) -> Error {
    Error::new(ErrorCode::NotFound, what)
}

/// `asset.mime` from the leading bytes: PDF, xlsx (zip) or octet-stream.
fn mime_for(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"%PDF-") {
        "application/pdf"
    } else if bytes.starts_with(b"PK\x03\x04") {
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
    } else {
        "application/octet-stream"
    }
}

// Hand-expanded `#[async_trait]` signatures: the crate has `async-trait` only as a dev-dependency.
impl DocStore for DocStoreImpl {
    fn add_version<'life0, 'async_trait>(
        &'life0 self,
        doc_id: DocId,
        bytes: Vec<u8>,
        template_ver: i32,
        snapshot: String,
    ) -> Pin<Box<dyn Future<Output = Result<DocVersion, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.put(doc_id, bytes, template_ver, snapshot))
    }

    fn file<'life0, 'async_trait>(
        &'life0 self,
        doc_id: DocId,
        ver: i32,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.read(doc_id, ver))
    }
}

/// Std-only async counter that lets `MAX_UPLOADS` uploads hold a permit at once.
#[derive(Default)]
struct Uploads {
    state: Mutex<UploadState>,
}

#[derive(Default)]
struct UploadState {
    active: usize,
    waiters: Vec<Waker>,
}

impl Uploads {
    fn lock(&self) -> MutexGuard<'_, UploadState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn acquire(&self) -> Acquire<'_> {
        Acquire { uploads: self }
    }
}

struct Acquire<'a> {
    uploads: &'a Uploads,
}

impl<'a> Future for Acquire<'a> {
    type Output = Permit<'a>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Permit<'a>> {
        let mut s = self.uploads.lock();
        if s.active < MAX_UPLOADS {
            s.active += 1;
            return Poll::Ready(Permit {
                uploads: self.uploads,
            });
        }
        // Keep one waker per waiting upload, however often it is polled.
        s.waiters.retain(|w| !w.will_wake(cx.waker()));
        s.waiters.push(cx.waker().clone());
        Poll::Pending
    }
}

/// Held for one upload; dropping it frees the slot and wakes the waiting uploads.
struct Permit<'a> {
    uploads: &'a Uploads,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let waiters = {
            let mut s = self.uploads.lock();
            s.active -= 1;
            std::mem::take(&mut s.waiters)
        };
        for w in waiters {
            w.wake();
        }
    }
}
