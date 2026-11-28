//! Store seam for `ExcessLedgerService` over `excess_entry` (contracts/sql/0003_trade_stock_alloc.sql).
//! Every method runs in the caller's txn. The Postgres impl belongs to a later unit.

use std::future::Future;

use toolaah_ports::{Error, ExcessEntryIn, Tx};
use toolaah_types::{AllocationId, CommodityId, ExcessEntryId, LegalEntityId, Qty};

/// A stored `excess_entry` row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExcessEntry {
    /// `id`.
    pub id: ExcessEntryId,
    /// `legal_entity_id`: the legal company the excess belongs to (FR-86).
    pub legal_entity_id: LegalEntityId,
    /// `commodity_id`.
    pub commodity_id: CommodityId,
    /// `qty_delta`, 4 dp in the commodity unit (FR-86).
    pub qty_delta: Qty,
    /// `alloc_id`.
    pub alloc_id: AllocationId,
    /// `reverses_id`: the entry this one reverses, if it is a reversal.
    pub reverses_id: Option<ExcessEntryId>,
}

/// Storage the M13 ledger reads and appends through. It has no update or delete.
pub trait ExcessStore: Send + Sync {
    /// Appends one entry, reversing `reverses_id` when set; returns the new id.
    fn insert(
        &self,
        tx: &mut Box<dyn Tx>,
        entry: ExcessEntryIn,
        reverses_id: Option<ExcessEntryId>,
    ) -> impl Future<Output = Result<ExcessEntryId, Error>> + Send;

    /// The entry `id`; `None` if it is unknown.
    fn get(
        &self,
        tx: &mut Box<dyn Tx>,
        id: ExcessEntryId,
    ) -> impl Future<Output = Result<Option<ExcessEntry>, Error>> + Send;

    /// Whether some entry has `reverses_id == id`.
    fn is_reversed(
        &self,
        tx: &mut Box<dyn Tx>,
        id: ExcessEntryId,
    ) -> impl Future<Output = Result<bool, Error>> + Send;
}
