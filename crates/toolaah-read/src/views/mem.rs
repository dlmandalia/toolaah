//! In-memory `ReadStore` over trade records, with the rules of `v_dashboard_party_period` and
//! `v_pending` (contracts/sql/0100_read_views.sql) and the status rule of `trade_delivery_v`
//! (contracts/sql/0003_trade_stock_alloc.sql).
//!
//! CR-224 `attention` follows the same records: `rate_pending` counts non-void `open_unpriced`
//! trades and `delivery_ready` lists non-void sells with `qty - allocated_qty > 0` and pending > 0.
//! The records model no short-closing (as `pending` above) and the store holds no
//! `sheet_old_excess_note` rows, so no record is `closed_short` and `stock_import` counts 0.

use std::collections::BTreeMap;

use toolaah_ports::{Error, ErrorCode, IstDate};

use super::store::{
    Attention, DashboardKey, DashboardRow, DeliveryReadyRow, PendingRow, ReadStore, StoreFuture,
};

/// `trade.side`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// `buy`.
    Buy,
    /// `sell`.
    Sell,
}

impl Side {
    fn as_str(self) -> &'static str {
        match self {
            Side::Buy => "buy",
            Side::Sell => "sell",
        }
    }
}

/// The `trade` columns the views read, plus `trade_delivery_v.delivered_qty`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeRecord {
    /// `trade.id`.
    pub trade_id: i64,
    /// `trade.side`.
    pub side: Side,
    /// `trade.counterparty_id`.
    pub counterparty_id: i64,
    /// `trade.commodity_id`.
    pub commodity_id: i64,
    /// `trade.qty`, 1e-4 base unit.
    pub qty: i64,
    /// `trade.gst_incl_price_paise`, paise per base unit.
    pub gst_incl_price_paise: Option<i64>,
    /// `trade.void`.
    pub void: bool,
    /// `trade.trade_day`.
    pub trade_day: IstDate,
    /// `trade.ref`.
    pub r#ref: String,
    /// `trade.promised_date`.
    pub promised_date: Option<IstDate>,
    /// `trade_delivery_v.delivered_qty`.
    pub delivered_qty: i64,
    /// `trade.price_state = 'OPEN_UNPRICED'`.
    pub open_unpriced: bool,
    /// Σ bar weight of the trade's non-`REVERSED` allocations (`trade_delivery_v.unallocated` is
    /// `qty` minus this).
    pub allocated_qty: i64,
    /// `party.display_name` of `counterparty_id`.
    pub party_name: String,
    /// `commodity.code` of `commodity_id`.
    pub commodity_code: String,
    /// `commodity.base_unit` of `commodity_id`.
    pub unit_code: String,
}

/// `ReadStore` over a fixed list of trade records.
#[derive(Clone, Debug, Default)]
pub struct MemStore {
    trades: Vec<TradeRecord>,
}

impl MemStore {
    /// A store holding `trades`, in any order.
    pub fn new(trades: Vec<TradeRecord>) -> MemStore {
        MemStore { trades }
    }

    fn dashboard(
        &self,
        after: Option<&DashboardKey>,
        n: usize,
    ) -> Result<Vec<DashboardRow>, Error> {
        #[derive(Default)]
        struct Acc {
            net_qty: i64,
            value_e4: i128,
            unpriced: i64,
        }
        let mut groups: BTreeMap<DashboardKey, Acc> = BTreeMap::new();
        for t in self.trades.iter().filter(|t| !t.void) {
            let key = DashboardKey {
                period: format!("{:04}-{:02}", t.trade_day.year, t.trade_day.month),
                counterparty_id: t.counterparty_id,
            };
            let acc = groups.entry(key).or_default();
            acc.net_qty = match t.side {
                Side::Buy => acc.net_qty.checked_add(t.qty),
                Side::Sell => acc.net_qty.checked_sub(t.qty),
            }
            .ok_or_else(|| overflow("net_qty"))?;
            match t.gst_incl_price_paise {
                Some(price) => {
                    let value = i128::from(t.qty) * i128::from(price);
                    acc.value_e4 = match t.side {
                        Side::Buy => acc.value_e4.checked_add(value),
                        Side::Sell => acc.value_e4.checked_sub(value),
                    }
                    .ok_or_else(|| overflow("net_value_paise"))?;
                }
                None => acc.unpriced += 1,
            }
        }
        let mut rows = Vec::new();
        for (key, acc) in groups {
            if after.is_some_and(|a| key <= *a) {
                continue;
            }
            if rows.len() == n {
                break;
            }
            rows.push(DashboardRow {
                counterparty_id: key.counterparty_id,
                period: key.period,
                net_qty: acc.net_qty,
                net_value_paise: round_e4(acc.value_e4)?,
                unpriced_count: acc.unpriced,
            });
        }
        Ok(rows)
    }

    fn pending(&self, after: Option<i64>, n: usize) -> Result<Vec<PendingRow>, Error> {
        let mut live: Vec<&TradeRecord> = self
            .trades
            .iter()
            .filter(|t| !t.void && after.is_none_or(|a| t.trade_id > a))
            .collect();
        live.sort_by_key(|t| t.trade_id);
        let mut rows = Vec::new();
        for t in live {
            if rows.len() == n {
                break;
            }
            let pending = t
                .qty
                .checked_sub(t.delivered_qty)
                .ok_or_else(|| overflow("pending"))?;
            if pending <= 0 {
                continue;
            }
            let status = if t.delivered_qty == 0 {
                "OPEN"
            } else {
                "PART_DELIVERED"
            };
            rows.push(PendingRow {
                trade_id: t.trade_id,
                r#ref: t.r#ref.clone(),
                side: t.side.as_str().to_owned(),
                counterparty_id: t.counterparty_id,
                commodity_id: t.commodity_id,
                trade_day: date(t.trade_day),
                promised_date: t.promised_date.map(date),
                qty: t.qty,
                delivered_qty: t.delivered_qty,
                pending,
                status: status.to_owned(),
            });
        }
        Ok(rows)
    }

    fn attention(&self, after_delivery: Option<i64>, n: usize) -> Result<Attention, Error> {
        let live = || self.trades.iter().filter(|t| !t.void);
        let rate_pending_count = live().filter(|t| t.open_unpriced).count();
        let mut ready: Vec<&TradeRecord> = live()
            .filter(|t| t.side == Side::Sell && after_delivery.is_none_or(|a| t.trade_id > a))
            .collect();
        ready.sort_by_key(|t| t.trade_id);
        let mut delivery_ready = Vec::new();
        for t in ready {
            if delivery_ready.len() == n {
                break;
            }
            let unallocated = t
                .qty
                .checked_sub(t.allocated_qty)
                .ok_or_else(|| overflow("unallocated"))?;
            let pending = t
                .qty
                .checked_sub(t.delivered_qty)
                .ok_or_else(|| overflow("pending"))?;
            if unallocated <= 0 || pending <= 0 {
                continue;
            }
            delivery_ready.push(DeliveryReadyRow {
                trade_id: t.trade_id,
                delivery_ref: t.r#ref.clone(),
                party_name: t.party_name.clone(),
                unallocated,
                commodity_code: t.commodity_code.clone(),
                unit_code: t.unit_code.clone(),
            });
        }
        Ok(Attention {
            rate_pending_count: i64::try_from(rate_pending_count)
                .map_err(|_| overflow("booking_count"))?,
            delivery_ready,
            stock_import_count: 0,
            stock_import_commodities: Vec::new(),
        })
    }
}

impl ReadStore for MemStore {
    fn dashboard_rows<'life0, 'async_trait>(
        &'life0 self,
        after: Option<DashboardKey>,
        n: usize,
    ) -> StoreFuture<'async_trait, Vec<DashboardRow>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        let rows = self.dashboard(after.as_ref(), n);
        Box::pin(async move { rows })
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
        let rows = self.pending(after, n);
        Box::pin(async move { rows })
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
        let attention = self.attention(after_delivery, n);
        Box::pin(async move { attention })
    }
}

/// `value_e4 / 10000` rounded once to whole paise, half away from zero (Postgres `round(numeric)`).
fn round_e4(value_e4: i128) -> Result<i64, Error> {
    let quot = value_e4 / 10_000;
    let rem = value_e4 % 10_000;
    let rounded = if rem.abs() * 2 >= 10_000 {
        quot + value_e4.signum()
    } else {
        quot
    };
    i64::try_from(rounded).map_err(|_| overflow("net_value_paise"))
}

fn date(d: IstDate) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

fn overflow(field: &'static str) -> Error {
    Error::new(ErrorCode::Internal, format!("{field} overflows i64"))
}
