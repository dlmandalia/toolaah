//! Storage the receipt flow reads and writes; the database version is W2 wiring.

use std::future::Future;

use smallvec::SmallVec;
use toolaah_ports::{Commodity, Error, WriteCtx};
use toolaah_types::{CommodityId, Qty, ReceiptId, TradeId};

/// The buy trade a receipt arrives against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceiptContext {
    /// Buy trade the bars arrive against (sql/0003 `receipt.trade_id`).
    pub trade_id: TradeId,
    /// Commodity of the trade (sql/0003 `bar.commodity_id`).
    pub commodity_id: CommodityId,
    /// Seq of the first bar; later bars follow in request order (sql/0003 `bar.seq`).
    pub first_seq: i32,
}

/// One bar row to insert (sql/0003 `bar`). The store makes the lot (one per receipt) and sets
/// `bar.supplier_party_id` from the trade it locks in the save txn (CR-067).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewBar {
    pub commodity_id: CommodityId,
    pub seq: i32,
    /// The request's bar no., byte for byte (FR-51).
    pub bar_no: String,
    /// Received weight at 1e-4 of the commodity base unit.
    pub weight: Qty,
    /// The request's brand, byte for byte; never invented (sql/0007 `bar.brand`, FR-102).
    pub brand: String,
}

/// A receipt and all its bars, saved in one step (04-lld/01-budgets-core M10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewReceipt {
    pub trade_id: TradeId,
    pub bars: SmallVec<[NewBar; 128]>,
}

/// Receipt storage. Async methods return `Send` futures without async_trait.
pub trait ReceiptStore: Send + Sync {
    /// The commodity row, or `None` if the id is unknown.
    fn commodity(&self, id: CommodityId) -> Option<Commodity>;

    /// The context of buy trade `trade_id`; writes nothing.
    fn context(
        &self,
        ctx: &WriteCtx,
        trade_id: TradeId,
    ) -> impl Future<Output = Result<ReceiptContext, Error>> + Send;

    /// Saves the receipt and every bar in one step; stamps `received_at`. Any error saves nothing.
    fn save(&self, receipt: NewReceipt) -> impl Future<Output = Result<ReceiptId, Error>> + Send;

    /// True only for a bar saved through `save` (FR-103).
    fn is_received(
        &self,
        commodity_id: CommodityId,
        bar_no: &str,
    ) -> impl Future<Output = Result<bool, Error>> + Send;
}
