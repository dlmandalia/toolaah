//! Store seam for `total` / `more` (sql/0003 `trade`, sql/0001 `commodity.package_qty`).

use std::future::Future;
use std::pin::Pin;

use toolaah_ports::{Error, Trade, TradeCreate};
use toolaah_types::{Qty, TradeId, Version};

/// Boxed `Send` future of a store call; the shape `#[async_trait]` generates, so implementers
/// (and `mockall::mock!`) write `#[async_trait] impl TotalMoreStore for ...` with `async fn`s.
pub type StoreFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

/// A trade as read for `total` / `more` (sql/0003 `trade`; sql/0001 `commodity`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredTrade {
    /// The trade at its stored version.
    pub trade: Trade,
    /// `trade.void` (sql/0003 `trade`).
    pub void: bool,
    /// The commodity's `package_qty` (one peti), in the same 1e-4 base unit as `trade.qty`.
    pub package_qty: Option<Qty>,
}

/// Result of the conditional quantity write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetQty {
    /// Written; the trade at the next version.
    Updated(Box<Trade>),
    /// The stored version was not the expected one; nothing written.
    Stale,
}

/// Storage for `total` / `more`. The implementation owns the transaction, the ledger event and
/// the commit. Declared in the `#[async_trait]` shape: each method is an `async fn` there.
pub trait TotalMoreStore: Send + Sync {
    /// The trade with its void flag and peti size, `None` if the id is unknown.
    fn read<'life0, 'async_trait>(
        &'life0 self,
        id: TradeId,
    ) -> StoreFuture<'async_trait, Option<StoredTrade>>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// Sets `qty` and `qty_packages = peti` if the version is `expected` (sql/0003 `trade`).
    fn set_qty<'life0, 'async_trait>(
        &'life0 self,
        id: TradeId,
        expected: Version,
        qty: Qty,
        peti: u32,
    ) -> StoreFuture<'async_trait, SetQty>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// Inserts a new trade; the store assigns id, ref and version.
    fn insert<'life0, 'async_trait>(
        &'life0 self,
        body: TradeCreate,
    ) -> StoreFuture<'async_trait, Trade>
    where
        'life0: 'async_trait,
        Self: 'async_trait;
}
