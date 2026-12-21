//! `PgFutureGateStore`: the G13 scan and the single sell-trade read (spec R9).

use sqlx::PgPool;
use toolaah_ports::{Error, IstDate};
use toolaah_types::TradeId;

use super::error::{internal, map};
use super::row::{date_text, parse_date};
use crate::future_gate::{DeliveryStatus, FutureGateStore, GateTrade};

/// The G13 predicate of `FutureGateStore::due_sell_trades`, `$1` = today. The `trade_open_sell_v`
/// (0227) term only narrows the scan to open sells by `trade_pkey` (CR-199).
const DUE_SELL_TRADES: &str = "SELECT t.id, to_char(t.promised_date, 'YYYY-MM-DD'), v.pending, \
     v.status, t.void \
     FROM trade_delivery_v v \
     JOIN trade t ON t.id = v.trade_id \
     WHERE t.id = ANY (ARRAY(SELECT trade_id FROM trade_open_sell_v)) \
     AND v.pending > 0 AND v.status IN ('OPEN', 'PART_DELIVERED') AND t.side = 'sell' \
     AND NOT t.void AND t.promised_date <= $1::date \
     ORDER BY t.id";

/// Sell trade `$1` with its view row, whatever its date, void flag or status.
const SELL_TRADE: &str = "SELECT t.id, to_char(t.promised_date, 'YYYY-MM-DD'), v.pending, \
     v.status, t.void \
     FROM trade_delivery_v v \
     JOIN trade t ON t.id = v.trade_id \
     WHERE t.id = $1 AND t.side = 'sell'";

type GateRow = (i64, Option<String>, i64, String, bool);

/// Postgres `FutureGateStore` over a pool.
#[derive(Clone)]
pub struct PgFutureGateStore {
    pool: PgPool,
}

impl PgFutureGateStore {
    /// Builds the store over `pool`.
    pub fn new(pool: PgPool) -> PgFutureGateStore {
        PgFutureGateStore { pool }
    }
}

fn gate_trade((id, promised, pending, status, void): GateRow) -> Result<GateTrade, Error> {
    let status = match status.as_str() {
        "OPEN" => DeliveryStatus::Open,
        "PART_DELIVERED" => DeliveryStatus::PartDelivered,
        "DELIVERED" => DeliveryStatus::Delivered,
        _ => return Err(internal("db: unknown trade_delivery_v.status")),
    };
    Ok(GateTrade {
        id: TradeId::new(id),
        promised_date: promised.as_deref().map(parse_date).transpose()?,
        pending,
        status,
        void,
    })
}

impl FutureGateStore for PgFutureGateStore {
    async fn due_sell_trades(&self, today: IstDate) -> Result<Vec<GateTrade>, Error> {
        let rows: Vec<GateRow> = sqlx::query_as(DUE_SELL_TRADES)
            .bind(date_text(today))
            .fetch_all(&self.pool)
            .await
            .map_err(map)?;
        rows.into_iter().map(gate_trade).collect()
    }

    async fn sell_trade(&self, id: TradeId) -> Result<Option<GateTrade>, Error> {
        let row: Option<GateRow> = sqlx::query_as(SELL_TRADE)
            .bind(id.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?;
        row.map(gate_trade).transpose()
    }
}
