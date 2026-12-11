//! `PgPathBStore`: Path B bar and trade reads from the pool and the pinned insert through the
//! `Tx` port (spec R6).

use sqlx::PgPool;
use toolaah_ports::{Error, ErrorCode, IstDate, Param, PlanLine, Tx};
use toolaah_types::{AllocationId, BarId, CommodityId, PartyId, Qty, TradeId};

use super::commit::TRADE_FOR_SHARE;
use super::error::{internal, map};
use super::row::{date_text, parse_date};
use crate::path_b::{LiveAlloc, OpenTrade, PathBStore, StockBar};

/// Every bar with `bar_no = $1`, its live allocation and the holder's name.
const BARS_BY_NO: &str = "SELECT b.id, b.commodity_id, b.weight, a.trade_id, p.display_name \
     FROM bar b \
     LEFT JOIN allocation a ON a.bar_id = b.id AND a.state <> 'REVERSED' \
     LEFT JOIN trade t ON t.id = a.trade_id \
     LEFT JOIN party p ON p.id = t.counterparty_id \
     WHERE b.bar_no = $1 \
     ORDER BY b.id";

/// Non-void sell trades of party `$1` and commodity `$2` with their allocated peti.
const OPEN_SELL_TRADES: &str = "SELECT t.id, to_char(t.trade_day, 'YYYY-MM-DD'), t.serial, \
     t.qty_packages, v.allocated_peti \
     FROM trade t \
     JOIN trade_delivery_v v ON v.trade_id = t.id \
     WHERE t.counterparty_id = $1 AND t.commodity_id = $2 AND t.side = 'sell' AND NOT t.void \
     ORDER BY t.trade_day, t.serial, t.id";

/// One `COMMITTED`, pinned row stamped from the bar's commodity (CR-036; NULL for gold). A
/// missing bar fails the foreign key; `None` back is a live-bar clash.
const INSERT_PINNED: &str = "INSERT INTO allocation \
     (bar_id, trade_id, state, pinned, delivery_date, package_qty) \
     VALUES ($1, $2, 'COMMITTED', true, $3::date, \
     (SELECT c.package_qty FROM bar b JOIN commodity c ON c.id = b.commodity_id WHERE b.id = $1)) \
     ON CONFLICT (bar_id) WHERE state <> 'REVERSED' DO NOTHING RETURNING id";

type BarRow = (i64, i64, i64, Option<i64>, Option<String>);
type TradeRow = (i64, String, i32, Option<i64>, i64);

/// Postgres `PathBStore` over a pool.
#[derive(Clone)]
pub struct PgPathBStore {
    pool: PgPool,
}

impl PgPathBStore {
    /// Builds the store over `pool`.
    pub fn new(pool: PgPool) -> PgPathBStore {
        PgPathBStore { pool }
    }
}

impl PathBStore for PgPathBStore {
    async fn bars_by_no(&self, bar_no: &str) -> Result<Vec<StockBar>, Error> {
        let rows: Vec<BarRow> = sqlx::query_as(BARS_BY_NO)
            .bind(bar_no)
            .fetch_all(&self.pool)
            .await
            .map_err(map)?;
        rows.into_iter()
            .map(|(id, commodity, weight, trade, holder)| {
                let live = match (trade, holder) {
                    (Some(t), Some(holder)) => Some(LiveAlloc {
                        trade_id: TradeId::new(t),
                        holder,
                    }),
                    (None, _) => None,
                    (Some(_), None) => return Err(internal("db: live allocation has no holder")),
                };
                Ok(StockBar {
                    id: BarId::new(id),
                    commodity_id: CommodityId::new(commodity),
                    weight: Qty::from_e4(weight),
                    live,
                })
            })
            .collect()
    }

    async fn open_sell_trades(
        &self,
        party: PartyId,
        commodity: CommodityId,
    ) -> Result<Vec<OpenTrade>, Error> {
        let rows: Vec<TradeRow> = sqlx::query_as(OPEN_SELL_TRADES)
            .bind(party.get())
            .bind(commodity.get())
            .fetch_all(&self.pool)
            .await
            .map_err(map)?;
        rows.into_iter()
            .map(|(id, day, serial, packages, allocated)| {
                let qty_packages = match packages {
                    Some(n) => Some(
                        u32::try_from(n).map_err(|_| internal("db: qty_packages out of range"))?,
                    ),
                    None => None,
                };
                Ok(OpenTrade {
                    id: TradeId::new(id),
                    trade_day: parse_date(&day)?,
                    serial,
                    qty_packages,
                    allocated_peti: u32::try_from(allocated)
                        .map_err(|_| internal("db: allocated_peti out of range"))?,
                })
            })
            .collect()
    }

    async fn save_pinned(
        &self,
        tx: &mut Box<dyn Tx>,
        lines: &[PlanLine],
        delivery_date: IstDate,
    ) -> Result<Vec<AllocationId>, Error> {
        if lines.is_empty() {
            return Ok(Vec::new());
        }
        let mut trades: Vec<TradeId> = lines.iter().map(|l| l.trade_id).collect();
        trades.sort_unstable();
        trades.dedup();
        for t in trades {
            if tx
                .fetch_i64(TRADE_FOR_SHARE, &[Param::I64(t.get())])
                .await?
                .is_none()
            {
                return Err(Error::new(ErrorCode::NotFound, "trade not found"));
            }
        }
        let date = date_text(delivery_date);
        let mut order: Vec<(usize, &PlanLine)> = lines.iter().enumerate().collect();
        order.sort_unstable_by_key(|(_, l)| l.bar_id);
        let mut ids: Vec<Option<AllocationId>> = vec![None; lines.len()];
        for (i, l) in order {
            let params = [
                Param::I64(l.bar_id.get()),
                Param::I64(l.trade_id.get()),
                Param::Text(date.clone().into()),
            ];
            let Some(id) = tx.fetch_i64(INSERT_PINNED, &params).await? else {
                return Err(Error::new(
                    ErrorCode::BarAllocated,
                    "bar already has a live allocation",
                ));
            };
            if let Some(slot) = ids.get_mut(i) {
                *slot = Some(AllocationId::new(id));
            }
        }
        ids.into_iter()
            .map(|id| id.ok_or_else(|| internal("a line got no allocation id")))
            .collect()
    }
}
