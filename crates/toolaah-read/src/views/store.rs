//! Read-only storage seam for `ReadViews`: rows of `v_dashboard_party_period` and `v_pending`
//! (contracts/sql/0100_read_views.sql). It has no write method.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use toolaah_ports::Error;

/// Boxed `Send` future, the shape `async_trait` gives each method.
pub type StoreFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

/// Sort key of a dashboard row: `period`, then `counterparty_id`, both ascending.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DashboardKey {
    /// Calendar month of `trade_day`, `"YYYY-MM"`.
    pub period: String,
    /// `trade.counterparty_id`.
    pub counterparty_id: i64,
}

/// One `v_dashboard_party_period` row (FR-33).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DashboardRow {
    /// `trade.counterparty_id`.
    pub counterparty_id: i64,
    /// Calendar month of `trade_day`, `"YYYY-MM"`.
    pub period: String,
    /// Non-void buys minus non-void sells, 1e-4 base unit.
    pub net_qty: i64,
    /// Σ(±qty × gst_incl_price_paise) / 10000 over priced non-void trades, rounded once, half away from zero.
    pub net_value_paise: i64,
    /// Non-void trades with no `gst_incl_price_paise`.
    pub unpriced_count: i64,
}

impl DashboardRow {
    /// This row's sort key.
    pub fn key(&self) -> DashboardKey {
        DashboardKey {
            period: self.period.clone(),
            counterparty_id: self.counterparty_id,
        }
    }
}

/// One `v_pending` row: a non-void trade with `pending > 0`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingRow {
    /// `trade.id`, the sort key.
    pub trade_id: i64,
    /// `trade.ref`.
    pub r#ref: String,
    /// `"buy"` or `"sell"`.
    pub side: String,
    /// `trade.counterparty_id`.
    pub counterparty_id: i64,
    /// `trade.commodity_id`.
    pub commodity_id: i64,
    /// `"YYYY-MM-DD"`.
    pub trade_day: String,
    /// `"YYYY-MM-DD"` or `None`.
    pub promised_date: Option<String>,
    /// `trade.qty`, 1e-4 base unit.
    pub qty: i64,
    /// `trade_delivery_v.delivered_qty`.
    pub delivered_qty: i64,
    /// `trade_delivery_v.pending` (qty - delivered_qty).
    pub pending: i64,
    /// `trade_delivery_v.status`: `OPEN` or `PART_DELIVERED`.
    pub status: String,
}

/// Read-only rows for the dashboard and pending views.
///
/// The methods are written out in the form `#[async_trait]` expands to (`async-trait` is a
/// dev-dependency of this crate only), so an implementor writes `#[async_trait] impl ReadStore`
/// with plain `async fn`s.
pub trait ReadStore: Send + Sync {
    /// Up to `n` dashboard rows with key strictly after `after`, in key order.
    fn dashboard_rows<'life0, 'async_trait>(
        &'life0 self,
        after: Option<DashboardKey>,
        n: usize,
    ) -> StoreFuture<'async_trait, Vec<DashboardRow>>
    where
        'life0: 'async_trait,
        Self: 'async_trait;

    /// Up to `n` pending rows with `trade_id` strictly after `after`, by `trade_id`.
    fn pending_rows<'life0, 'async_trait>(
        &'life0 self,
        after: Option<i64>,
        n: usize,
    ) -> StoreFuture<'async_trait, Vec<PendingRow>>
    where
        'life0: 'async_trait,
        Self: 'async_trait;
}

impl<T: ReadStore + ?Sized> ReadStore for Arc<T> {
    fn dashboard_rows<'life0, 'async_trait>(
        &'life0 self,
        after: Option<DashboardKey>,
        n: usize,
    ) -> StoreFuture<'async_trait, Vec<DashboardRow>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        (**self).dashboard_rows(after, n)
    }

    fn pending_rows<'life0, 'async_trait>(
        &'life0 self,
        after: Option<i64>,
        n: usize,
    ) -> StoreFuture<'async_trait, Vec<PendingRow>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        (**self).pending_rows(after, n)
    }
}
