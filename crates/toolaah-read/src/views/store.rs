//! Read-only storage seam for `ReadViews`: rows of `v_dashboard_party_period` and `v_pending`
//! (contracts/sql/0100_read_views.sql), and the CR-224 attention figures over `trade`,
//! `trade_delivery_v`, `party`, `commodity` and `sheet_old_excess_note`. It has no write method.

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

/// One CR-224 `delivery_ready` source row: a non-void sell trade with `trade_delivery_v.unallocated
/// > 0`, `pending > 0` and not `closed_short`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryReadyRow {
    /// `trade.id`, the sort key.
    pub trade_id: i64,
    /// `trade.ref`.
    pub delivery_ref: String,
    /// `party.display_name` of `trade.counterparty_id`.
    pub party_name: String,
    /// `trade_delivery_v.unallocated`, 1e-4 base unit.
    pub unallocated: i64,
    /// `commodity.code`.
    pub commodity_code: String,
    /// `commodity.base_unit`.
    pub unit_code: String,
}

/// The CR-224 attention figures `pending` starts with, read in one transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attention {
    /// Non-void trades with `price_state = 'OPEN_UNPRICED'`.
    pub rate_pending_count: i64,
    /// Up to the asked number of [`DeliveryReadyRow`]s after the asked trade id, by `trade_id`.
    pub delivery_ready: Vec<DeliveryReadyRow>,
    /// `sheet_old_excess_note` rows with `cleared = false`.
    pub stock_import_count: i64,
    /// The distinct `commodity` values of those rows, as stored (untrimmed, in any order).
    pub stock_import_commodities: Vec<String>,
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

    /// The attention figures, with up to `n` delivery-ready rows with `trade_id` strictly after
    /// `after_delivery` (from the first when `None`).
    fn attention<'life0, 'async_trait>(
        &'life0 self,
        after_delivery: Option<i64>,
        n: usize,
    ) -> StoreFuture<'async_trait, Attention>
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

    fn attention<'life0, 'async_trait>(
        &'life0 self,
        after_delivery: Option<i64>,
        n: usize,
    ) -> StoreFuture<'async_trait, Attention>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        (**self).attention(after_delivery, n)
    }
}
