//! `PgApproveStore`: `ApproveStore` through the caller's `Tx` port only (`execute` / `fetch_i64`).

use toolaah_ports::{DocKind, DocState, Error, ErrorCode, Param, Tx};
use toolaah_types::{DocId, Version};

use crate::approve::{ApproveStore, DoRow};

/// `ApproveStore` over the caller's txn; holds no pool and never begins, commits or rolls back.
#[derive(Clone, Copy, Debug, Default)]
pub struct PgApproveStore;

impl PgApproveStore {
    /// The store.
    pub fn new() -> PgApproveStore {
        PgApproveStore
    }
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

fn kind(code: i64) -> Result<DocKind, Error> {
    match code {
        0 => Ok(DocKind::Do),
        1 => Ok(DocKind::Proforma),
        2 => Ok(DocKind::Allotment),
        3 => Ok(DocKind::PackingList),
        4 => Ok(DocKind::AuthorityLetter),
        _ => Err(internal("unknown doc kind")),
    }
}

fn state(code: i64) -> Result<DocState, Error> {
    match code {
        0 => Ok(DocState::Draft),
        1 => Ok(DocState::Issued),
        2 => Ok(DocState::Superseded),
        3 => Ok(DocState::Sent),
        _ => Err(internal("unknown doc_version state")),
    }
}

fn int(v: i64, detail: &'static str) -> Result<i32, Error> {
    i32::try_from(v).map_err(|_| internal(detail))
}

impl ApproveStore for PgApproveStore {
    async fn lock_and_read(
        &self,
        tx: &mut Box<dyn Tx>,
        id: DocId,
    ) -> Result<Option<DoRow>, Error> {
        let doc = [Param::I64(id.get())];
        let Some(k) = tx
            .fetch_i64(
                "SELECT CASE kind WHEN 'DO' THEN 0 WHEN 'PROFORMA' THEN 1 WHEN 'ALLOTMENT' THEN 2 \
                 WHEN 'PACKING_LIST' THEN 3 WHEN 'AUTHORITY_LETTER' THEN 4 ELSE -1 END::bigint \
                 FROM doc WHERE id = $1 FOR UPDATE",
                &doc,
            )
            .await?
        else {
            return Ok(None);
        };
        let kind = kind(k)?;
        let current_ver = tx
            .fetch_i64("SELECT current_ver::bigint FROM doc WHERE id = $1", &doc)
            .await?
            .ok_or_else(|| internal("locked doc row is missing"))?;
        let version = tx
            .fetch_i64("SELECT version::bigint FROM doc WHERE id = $1", &doc)
            .await?
            .ok_or_else(|| internal("locked doc row is missing"))?;
        let s = tx
            .fetch_i64(
                "SELECT CASE state WHEN 'DRAFT' THEN 0 WHEN 'ISSUED' THEN 1 WHEN 'SUPERSEDED' THEN 2 \
                 WHEN 'SENT' THEN 3 ELSE -1 END::bigint \
                 FROM doc_version WHERE doc_id = $1 AND ver = $2 FOR UPDATE",
                &[Param::I64(id.get()), Param::I64(current_ver)],
            )
            .await?
            .ok_or_else(|| internal("doc current version row is missing"))?;
        Ok(Some(DoRow {
            kind,
            state: state(s)?,
            current_ver: int(current_ver, "doc current_ver out of range")?,
            version: Version::new(int(version, "doc version out of range")?),
        }))
    }

    async fn mark_issued(
        &self,
        tx: &mut Box<dyn Tx>,
        id: DocId,
        expected: Version,
    ) -> Result<Version, Error> {
        let next = expected
            .get()
            .checked_add(1)
            .ok_or_else(|| internal("doc version overflow"))?;
        let bumped = tx
            .execute(
                "UPDATE doc SET version = version + 1, updated_at = now() \
                 WHERE id = $1 AND version = $2",
                &[Param::I64(id.get()), Param::I64(i64::from(expected.get()))],
            )
            .await?;
        if bumped == 0 {
            return Err(Error::new(ErrorCode::VersionStale, "DO version is stale"));
        }
        let issued = tx
            .execute(
                "UPDATE doc_version SET state = 'ISSUED', version = version + 1, updated_at = now() \
                 WHERE doc_id = $1 AND ver = (SELECT current_ver FROM doc WHERE id = $1) \
                 AND state = 'DRAFT'",
                &[Param::I64(id.get())],
            )
            .await?;
        if issued == 0 {
            return Err(internal("DO current version is not DRAFT"));
        }
        Ok(Version::new(next))
    }
}
