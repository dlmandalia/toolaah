//! `Storage` on Postgres (sql/0004 `asset`, `asset_chunk`, `doc`, `doc_version`).

use sqlx::PgPool;
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::{DocId, DocVersionId};

use super::error::map;
use super::{asset_state, state_text};
use crate::docstore::{
    AssetState, NewAsset, Storage, StorageFuture, VersionOutcome, VersionPlan, VersionWrite,
};

const CURRENT_VER: &str = "select current_ver from doc where id = $1";
const ASSET_STATE: &str = "select state from asset where sha256 = $1";
const VERSION_SHA: &str = "select asset_sha256 from doc_version where doc_id = $1 and ver = $2";
const CHUNKS: &str = "select seq, bytes from asset_chunk where sha256 = $1 order by seq";

const UPSERT_ASSET: &str = "insert into asset (sha256, size, chunks, mime, state) \
     values ($1, $2, $3, $4, 'UPLOADING') \
     on conflict (sha256) do update set size = excluded.size, chunks = excluded.chunks, \
     mime = excluded.mime, state = 'UPLOADING', version = asset.version + 1, updated_at = now() \
     where asset.state = 'UPLOADING'";
const WRITE_CHUNK: &str = "insert into asset_chunk (sha256, seq, bytes) values ($1, $2, $3) \
     on conflict (sha256, seq) do update set bytes = excluded.bytes, \
     version = asset_chunk.version + 1, updated_at = now()";
const MARK_COMPLETE: &str = "update asset set state = 'COMPLETE', version = version + 1, \
     updated_at = now() \
     where sha256 = $1 and chunks = (select count(*) from asset_chunk where sha256 = $1)";

const LOCK_TIMEOUT: &str = "select set_config('lock_timeout', '1000ms', true)";
/// The only row lock `PgStorage` takes; `doc` comes before `doc_version` in the lock order.
const LOCK_DOC: &str = "select current_ver from doc where id = $1 for update";
const INSERT_VERSION: &str = "insert into doc_version \
     (doc_id, ver, asset_sha256, state, template_ver, snapshot, supersedes_ver) \
     values ($1, $2, $3, $4, $5, $6::jsonb, $7) \
     on conflict (doc_id, ver) do nothing returning id";
const SUPERSEDE: &str = "update doc_version set state = 'SUPERSEDED', version = version + 1, \
     updated_at = now() where doc_id = $1 and ver = $2";
const SET_CURRENT_VER: &str =
    "update doc set current_ver = $2, version = version + 1, updated_at = now() where id = $1";

/// `Storage` over a pool; every method is its own READ COMMITTED transaction.
#[derive(Clone)]
pub struct PgStorage {
    pool: PgPool,
}

impl PgStorage {
    /// Wraps the write pool.
    pub fn new(pool: PgPool) -> PgStorage {
        PgStorage { pool }
    }

    async fn upsert(&self, asset: NewAsset) -> Result<(), Error> {
        let mut tx = self.pool.begin().await.map_err(map)?;
        // A COMPLETE row matches no `where` and stays as it is.
        sqlx::query(UPSERT_ASSET)
            .bind(&asset.sha256[..])
            .bind(asset.size)
            .bind(asset.chunks)
            .bind(asset.mime)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        tx.commit().await.map_err(map)
    }

    async fn chunk(&self, sha256: [u8; 32], seq: i32, bytes: Vec<u8>) -> Result<(), Error> {
        let mut tx = self.pool.begin().await.map_err(map)?;
        sqlx::query(WRITE_CHUNK)
            .bind(&sha256[..])
            .bind(seq)
            .bind(bytes)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        tx.commit().await.map_err(map)
    }

    async fn complete(&self, sha256: [u8; 32]) -> Result<(), Error> {
        let mut tx = self.pool.begin().await.map_err(map)?;
        let done = sqlx::query(MARK_COMPLETE)
            .bind(&sha256[..])
            .execute(&mut *tx)
            .await
            .map_err(map)?
            .rows_affected();
        if done == 0 {
            tx.rollback().await.map_err(map)?;
            return Err(Error::new(
                ErrorCode::Internal,
                "asset missing or chunks incomplete",
            ));
        }
        tx.commit().await.map_err(map)
    }

    async fn version(&self, doc_id: DocId, plan: VersionPlan<'_>) -> Result<VersionOutcome, Error> {
        let mut tx = self.pool.begin().await.map_err(map)?;
        sqlx::query(LOCK_TIMEOUT)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        let current: Option<i32> = sqlx::query_scalar(LOCK_DOC)
            .bind(doc_id.get())
            .fetch_optional(&mut *tx)
            .await
            .map_err(map)?;
        let Some(current) = current else {
            tx.rollback().await.map_err(map)?;
            return Err(Error::new(ErrorCode::NotFound, "doc"));
        };
        let w: VersionWrite = plan(current);
        let state = state_text(w.state)?;
        let asset: Option<String> = sqlx::query_scalar(ASSET_STATE)
            .bind(&w.asset_sha256[..])
            .fetch_optional(&mut *tx)
            .await
            .map_err(map)?;
        if asset.as_deref() != Some("COMPLETE") {
            tx.rollback().await.map_err(map)?;
            return Err(Error::new(
                ErrorCode::Internal,
                "version asset not complete",
            ));
        }
        let id: Option<i64> = sqlx::query_scalar(INSERT_VERSION)
            .bind(doc_id.get())
            .bind(w.ver)
            .bind(&w.asset_sha256[..])
            .bind(state)
            .bind(w.template_ver)
            .bind(&w.snapshot)
            .bind(w.supersedes_ver)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map)?;
        let Some(id) = id else {
            tx.rollback().await.map_err(map)?;
            return Ok(VersionOutcome::Clash);
        };
        if let Some(old) = w.supersedes_ver {
            let marked = sqlx::query(SUPERSEDE)
                .bind(doc_id.get())
                .bind(old)
                .execute(&mut *tx)
                .await
                .map_err(map)?
                .rows_affected();
            if marked == 0 {
                tx.rollback().await.map_err(map)?;
                return Err(Error::new(
                    ErrorCode::Internal,
                    "superseded version missing",
                ));
            }
        }
        sqlx::query(SET_CURRENT_VER)
            .bind(doc_id.get())
            .bind(w.ver)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        tx.commit().await.map_err(map)?;
        Ok(VersionOutcome::Inserted {
            id: DocVersionId::new(id),
            ver: w.ver,
        })
    }
}

impl Storage for PgStorage {
    fn current_ver(&self, doc_id: DocId) -> StorageFuture<'_, Option<i32>> {
        Box::pin(async move {
            sqlx::query_scalar(CURRENT_VER)
                .bind(doc_id.get())
                .fetch_optional(&self.pool)
                .await
                .map_err(map)
        })
    }

    fn asset_state(&self, sha256: [u8; 32]) -> StorageFuture<'_, Option<AssetState>> {
        Box::pin(async move {
            let state: Option<String> = sqlx::query_scalar(ASSET_STATE)
                .bind(&sha256[..])
                .fetch_optional(&self.pool)
                .await
                .map_err(map)?;
            state.as_deref().map(asset_state).transpose()
        })
    }

    fn upsert_asset(&self, asset: NewAsset) -> StorageFuture<'_, ()> {
        Box::pin(self.upsert(asset))
    }

    fn write_chunk(&self, sha256: [u8; 32], seq: i32, bytes: Vec<u8>) -> StorageFuture<'_, ()> {
        Box::pin(self.chunk(sha256, seq, bytes))
    }

    fn mark_complete(&self, sha256: [u8; 32]) -> StorageFuture<'_, ()> {
        Box::pin(self.complete(sha256))
    }

    fn version_tx<'a>(
        &'a self,
        doc_id: DocId,
        plan: VersionPlan<'a>,
    ) -> StorageFuture<'a, VersionOutcome> {
        Box::pin(self.version(doc_id, plan))
    }

    fn version_sha(&self, doc_id: DocId, ver: i32) -> StorageFuture<'_, Option<[u8; 32]>> {
        Box::pin(async move {
            let sha: Option<Vec<u8>> = sqlx::query_scalar(VERSION_SHA)
                .bind(doc_id.get())
                .bind(ver)
                .fetch_optional(&self.pool)
                .await
                .map_err(map)?;
            sha.map(|s| {
                <[u8; 32]>::try_from(s.as_slice())
                    .map_err(|_| Error::new(ErrorCode::Internal, "version sha256 is not 32 bytes"))
            })
            .transpose()
        })
    }

    fn chunks(&self, sha256: [u8; 32]) -> StorageFuture<'_, Vec<(i32, Vec<u8>)>> {
        Box::pin(async move {
            sqlx::query_as(CHUNKS)
                .bind(&sha256[..])
                .fetch_all(&self.pool)
                .await
                .map_err(map)
        })
    }
}
