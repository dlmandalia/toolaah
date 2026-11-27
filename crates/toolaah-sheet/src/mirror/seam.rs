//! Sheet seam: the few sheet operations the mirror needs (03-hld-modules §2 M27). A later wiring
//! unit implements it over the real sheet; tests use an in-memory fake.

use std::fmt;
use std::future::Future;

use serde::Deserialize;

/// Who can reach the sheet; each case carries its identifier (FR-66, FR-106).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Principal {
    /// The core service identity, the sheet's one writer (03-hld §1 item 1).
    Core(String),
    /// A bot that wrote the sheet before go-live; kept for shadow and rollback (FR-66).
    Bot(String),
    /// A person viewing the mirror (FR-106).
    Person(String),
}

/// A principal's access level on the sheet (FR-106).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Access {
    /// May edit cells.
    Edit,
    /// May view only.
    Read,
    /// No access.
    None,
}

/// One mirrored row: the record id and its cells in column order (03-hld-modules §2 M27).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    /// Record id; the upsert key within a tab.
    pub id: String,
    /// Cell values in column order.
    pub cells: Vec<String>,
}

/// A failed sheet call. It carries no cell contents (04-lld/01-budgets-edge M27: `INTERNAL ->
/// outbox retry`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SheetError;

impl fmt::Display for SheetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("sheet call failed")
    }
}

impl std::error::Error for SheetError {}

/// Sheet operations behind the mirror (03-hld-modules §2 M27). It never reads cell values back.
pub trait SheetApi: Send + Sync {
    /// Upserts `rows` into `tab`, keyed by `Row::id` (04-lld/01-budgets-edge M27: batch <= 500).
    fn write_rows(
        &self,
        tab: &str,
        rows: &[Row],
    ) -> impl Future<Output = Result<(), SheetError>> + Send;

    /// Lists every principal with its access level (FR-106).
    fn list_access(
        &self,
    ) -> impl Future<Output = Result<Vec<(Principal, Access)>, SheetError>> + Send;

    /// Sets one principal's access level (FR-66, FR-106).
    fn set_access(
        &self,
        who: &Principal,
        access: Access,
    ) -> impl Future<Output = Result<(), SheetError>> + Send;
}
