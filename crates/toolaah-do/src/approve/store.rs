//! Store seam for `DoApprove`: the DO row read and the `DRAFT` -> `ISSUED` update over `doc` and
//! `doc_version` (contracts/sql/0004_docs_vaults_templates.sql). The Postgres impl belongs to the wave integrator.

use std::future::Future;

use toolaah_ports::{DocKind, DocState, Error, Tx};
use toolaah_types::{DocId, Version};

/// The locked DO as approve sees it: `doc` plus the state of its current `doc_version`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoRow {
    /// `doc.kind`.
    pub kind: DocKind,
    /// `doc_version.state` of version `current_ver`.
    pub state: DocState,
    /// `doc.current_ver`, the N of vN.
    pub current_ver: i32,
    /// `doc.version`, the row lock.
    pub version: Version,
}

/// The two DO operations approve needs, both in the caller's txn.
///
/// A real store locks `doc` then `doc_version` with `FOR UPDATE` (lock order doc -> doc_version ->
/// series -> ask -> setting -> ledger_head), and returns `VERSION_STALE` or `SERIES_CONFLICT` as typed
/// errors. It cannot write a sender, change the DO content or number, or move a state other than to `ISSUED`.
pub trait ApproveStore: Send + Sync {
    /// Locks and reads DO `id`; `None` if no doc has that id.
    fn lock_and_read(
        &self,
        tx: &mut Box<dyn Tx>,
        id: DocId,
    ) -> impl Future<Output = Result<Option<DoRow>, Error>> + Send;

    /// Sets the current version of DO `id` to `ISSUED` and bumps `doc.version` from `expected`;
    /// returns the new version.
    fn mark_issued(
        &self,
        tx: &mut Box<dyn Tx>,
        id: DocId,
        expected: Version,
    ) -> impl Future<Output = Result<Version, Error>> + Send;
}
