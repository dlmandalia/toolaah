//! Storage seam of the commit step: one read outside the txn, one insert inside it (spec R3).

use std::future::Future;
use std::pin::Pin;

use toolaah_ports::{AllotRun, Error, IstDate, SolveInput, Tx};
use toolaah_types::{AllocationId, BarId, CommodityId, Qty, TradeId, Version};

use crate::bar_cap::CapHit;

/// Boxed `Send` future, the exact shape `#[async_trait]` generates, so implementors may write
/// `#[async_trait] impl CommitStore for ...` with plain `async fn`s.
type StoreFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

/// What `CommitStore::snapshot` read for one run: the solver input plus what the save needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunSnapshot {
    /// Candidate trades, bars and live pins handed to M11 unchanged; pinned bars are in
    /// `input.bars` as well as in `input.pins`.
    pub input: SolveInput,
    /// One entry per bar in `input.bars`, which includes the pinned bars.
    pub bars: Vec<BarMeta>,
    /// Current `trade.version` of each candidate trade, re-checked under lock by `save`.
    pub trades: Vec<TradeVersion>,
    /// `Some` when the M11 bar cap left free bars out of `input.bars` (CR-106, ADR-031 §4): the
    /// commit logs the hit and an infeasible solve is the "narrow by lot" error.
    pub bar_cap: Option<CapHit>,
    /// Earliest `promised_date` of the party's open sell trades due after the run date, set only
    /// when there is no candidate trade: the commit refuses the run as not yet due (CR-161,
    /// FR-124).
    pub not_due_until: Option<IstDate>,
}

/// Per-bar data the solver does not carry (sql/0003 `bar`, `commodity`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarMeta {
    /// `bar.id`.
    pub bar_id: BarId,
    /// `bar.commodity_id`, copied into the excess entry.
    pub commodity_id: CommodityId,
    /// Package size of the bar's commodity, in the same unit as `SolveBar::weight` (ADR-004).
    pub package_qty: Qty,
    /// `commodity.package_qty` exactly as `snapshot` read it: NULL (`None`) for a commodity with
    /// no package, such as the gold seed. The only source of [`NewAllocation::package_qty`]
    /// (CR-036).
    pub commodity_package_qty: Option<Qty>,
}

/// A candidate trade's version as read by the snapshot (sql/0003 `trade.version`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TradeVersion {
    /// `trade.id`.
    pub trade_id: TradeId,
    /// `trade.version` at snapshot time.
    pub version: Version,
}

/// One `allocation` row to insert with state `COMMITTED` (sql/0003 `allocation`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewAllocation {
    /// `allocation.bar_id`.
    pub bar_id: BarId,
    /// `allocation.trade_id`.
    pub trade_id: TradeId,
    /// `allocation.pinned`.
    pub pinned: bool,
    /// `allocation.delivery_date`, the run date.
    pub delivery_date: IstDate,
    /// Trade version from the snapshot; a different version under lock is `VERSION_STALE`.
    pub trade_version: Version,
    /// `allocation.package_qty` (0211, U2.58): stamped at commit from the commodity row via
    /// [`BarMeta::commodity_package_qty`]; `None` (NULL) for a commodity with no package.
    pub package_qty: Option<Qty>,
}

/// An inserted allocation row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedAllocation {
    /// `allocation.id`.
    pub alloc_id: AllocationId,
    /// `allocation.bar_id`.
    pub bar_id: BarId,
}

/// Storage the commit step needs. The SQL implementation is U2.05; this crate ships none.
pub trait CommitStore: Send + Sync {
    /// Reads the run's candidate trades, bars and live pins, outside any write txn; pinned
    /// bars go in `input.bars` as well as in `input.pins`.
    fn snapshot<'life0, 'life1, 'async_trait>(
        &'life0 self,
        run: &'life1 AllotRun,
    ) -> StoreFuture<'async_trait, RunSnapshot>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait;

    /// Inserts `rows` as `COMMITTED` allocations in the caller's txn. A 23505 on
    /// `allocation_bar_live_uq` is `BAR_ALLOCATED`; a changed trade version is `VERSION_STALE`.
    ///
    /// The SQL implementation must also:
    /// - write each row's [`NewAllocation::package_qty`] to `allocation.package_qty` as given,
    ///   with no re-read of `commodity` and no default (CR-036, 04-lld/11-delta-v057-data.md §1);
    /// - M5: take `trade FOR SHARE` (or `FOR UPDATE`) on each row's trade before the first
    ///   allocation write (04-lld/10-delta-v053-txn.md §5).
    fn save<'life0, 'life1, 'life2, 'async_trait>(
        &'life0 self,
        tx: &'life1 mut Box<dyn Tx>,
        rows: &'life2 [NewAllocation],
    ) -> StoreFuture<'async_trait, Vec<SavedAllocation>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        'life2: 'async_trait,
        Self: 'async_trait;
}
