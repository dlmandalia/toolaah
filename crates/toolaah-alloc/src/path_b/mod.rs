//! M12 Path B: check a hand-made allotment xlsx bar by bar and save every bar pinned (FR-112..114).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::sync::Arc;

use toolaah_ports::{
    AliasMatcher, Clock, Db, Error, ErrorCode, Ingest, IstDate, Ledger, Plan, PlanLine, Tx, Units,
    WriteCtx,
};
use toolaah_types::{AllocationId, BarId, CommodityId, PartyId, Qty, TradeId};

/// A received bar with a given `bar_no` (sql/0003 `bar`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockBar {
    /// `bar.id`.
    pub id: BarId,
    /// `bar.commodity_id`.
    pub commodity_id: CommodityId,
    /// `bar.weight` at 1e-4 of the base unit.
    pub weight: Qty,
    /// The bar's live allocation, if any (`allocation_bar_live_uq`).
    pub live: Option<LiveAlloc>,
}

/// A live allocation of a bar and who holds it (sql/0003 `allocation`, `trade.counterparty_id`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveAlloc {
    /// `allocation.trade_id`.
    pub trade_id: TradeId,
    /// Counterparty name of that trade.
    pub holder: String,
}

/// An open, non-void sell trade (sql/0003 `trade`, `trade_delivery_v.allocated_peti`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTrade {
    /// `trade.id`.
    pub id: TradeId,
    /// `trade.trade_day`.
    pub trade_day: IstDate,
    /// `trade.serial`.
    pub serial: i32,
    /// `trade.qty_packages`.
    pub qty_packages: Option<u32>,
    /// Live allocations of the trade, one per peti.
    pub allocated_peti: u32,
}

/// Reads and writes Path B needs beyond the shared ports.
pub trait PathBStore: Send + Sync {
    /// Every received bar with exactly this `bar_no`.
    fn bars_by_no(&self, bar_no: &str)
    -> impl Future<Output = Result<Vec<StockBar>, Error>> + Send;
    /// Non-void sell trades of `party` for `commodity`.
    fn open_sell_trades(
        &self,
        party: PartyId,
        commodity: CommodityId,
    ) -> impl Future<Output = Result<Vec<OpenTrade>, Error>> + Send;
    /// Inserts one `COMMITTED`, pinned allocation per line in bar-id order inside `tx`; ids come back
    /// in `lines` order. `BAR_ALLOCATED` when a bar already has a live allocation.
    fn save_pinned(
        &self,
        tx: &mut Box<dyn Tx>,
        lines: &[PlanLine],
        delivery_date: IstDate,
    ) -> impl Future<Output = Result<Vec<AllocationId>, Error>> + Send;
}

/// Path B of `AllocService` (03-hld-modules §2 M12; paths/alloc.yaml `POST /allotments/manual`).
pub struct PathBService<S: PathBStore> {
    ingest: Arc<dyn Ingest>,
    alias: Arc<dyn AliasMatcher>,
    units: Arc<dyn Units>,
    db: Arc<dyn Db>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
    store: S,
}

impl<S: PathBStore> PathBService<S> {
    /// Builds the service from its ports and store.
    pub fn new(
        ingest: Arc<dyn Ingest>,
        alias: Arc<dyn AliasMatcher>,
        units: Arc<dyn Units>,
        db: Arc<dyn Db>,
        ledger: Arc<dyn Ledger>,
        clock: Arc<dyn Clock>,
        store: S,
    ) -> PathBService<S> {
        PathBService {
            ingest,
            alias,
            units,
            db,
            ledger,
            clock,
            store,
        }
    }

    /// `AllocService::path_b`: checks every bar (FR-112), saves nothing if any fails (FR-113), else
    /// saves all bars pinned with one audit event each (FR-114).
    pub async fn path_b(&self, _ctx: &WriteCtx, _xlsx: Vec<u8>) -> Result<Plan, Error> {
        let _ = (
            &self.ingest,
            &self.alias,
            &self.units,
            &self.db,
            &self.ledger,
            &self.clock,
            &self.store,
        );
        Err(Error::new(ErrorCode::Internal, "path_b not built"))
    }
}
