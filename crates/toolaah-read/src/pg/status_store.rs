//! `PgStatusStore`: rows of `v_trade_position` (contracts/sql/0105) for `status_sse::StatusReader`,
//! one READ ONLY REPEATABLE READ transaction per call.
//!
//! CR-224 `summary` reads the gold and silver positions (`commodity`, `trade`, `trade_delivery_v`,
//! contracts/sql/0216) and the desk counts (`trade`, `allocation`) in one such transaction. The
//! business day is `Clock::today_ist()` bound as a `date`; no statement reads the DB clock.

use std::sync::Arc;

use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use toolaah_ports::{Clock, Error, ErrorCode, IstDate};
use toolaah_types::{TradeId, Version};

use super::error::{db, limit};
use crate::pending_delivery::BEGIN_SQL;
use crate::status_sse::{
    CommodityPosition, DeskCounts, PositionRow, StatusStore, StatusSummary, StoreFuture,
};

/// Up to `$2` position rows with `trade_id > $1`, all when `$1` is NULL, by `trade_id`.
const POSITIONS_SQL: &str = "SELECT trade_id, ref, version, qty, delivered_qty, pending, status \
     FROM v_trade_position WHERE $1::bigint IS NULL OR trade_id > $1::bigint \
     ORDER BY trade_id LIMIT $2";

/// Per commodity `gold` and `silver`: code, base unit and Σ `trade_delivery_v.pending` over its
/// non-void sell and buy trades (0 with none). The sums are numeric cast to bigint, so an overflow
/// is an error, never a wrapped value.
const POSITIONS_SUMMARY_SQL: &str = "SELECT c.code, c.base_unit, \
     coalesce(sum(v.pending) FILTER (WHERE t.side = 'sell'), 0)::bigint AS sales, \
     coalesce(sum(v.pending) FILTER (WHERE t.side = 'buy'), 0)::bigint AS purchases \
     FROM commodity c LEFT JOIN trade t ON t.commodity_id = c.id AND NOT t.void \
     LEFT JOIN trade_delivery_v v ON v.trade_id = t.id \
     WHERE c.code IN ('gold', 'silver') GROUP BY c.id, c.code, c.base_unit";

/// The desk counts for the business day `$1` (`YYYY-MM-DD`).
const DESK_SQL: &str = "SELECT \
     (SELECT count(*) FROM trade WHERE NOT void AND side = 'sell' AND trade_day = $1::date) \
     AS sales_count, \
     (SELECT count(*) FROM trade WHERE NOT void AND side = 'buy' AND trade_day = $1::date) \
     AS purchases_count, \
     (SELECT count(*) FROM trade t WHERE NOT t.void AND t.side = 'sell' AND EXISTS \
     (SELECT 1 FROM allocation a WHERE a.trade_id = t.id AND a.state IN ('COMMITTED', 'BILLED') \
     AND a.delivery_date <= $1::date)) AS awaiting_receipt_count";

/// `StatusStore` over a pool it owns; it writes nothing. `clock` gives the desk's business day.
#[derive(Clone)]
pub struct PgStatusStore {
    pool: PgPool,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for PgStatusStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PgStatusStore")
            .field("pool", &self.pool)
            .finish_non_exhaustive()
    }
}

impl PgStatusStore {
    /// Store over `pool`; the desk counts are for `clock.today_ist()` at each read.
    pub fn new(pool: PgPool, clock: Arc<dyn Clock>) -> PgStatusStore {
        PgStatusStore { pool, clock }
    }

    async fn read_summary(&self) -> Result<StatusSummary, Error> {
        let today = date(self.clock.today_ist());
        let mut tx = self.pool.begin().await.map_err(db)?;
        sqlx::query(BEGIN_SQL).execute(&mut *tx).await.map_err(db)?;
        let positions = sqlx::query(POSITIONS_SUMMARY_SQL)
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?
            .iter()
            .map(commodity_position)
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        let desk = sqlx::query(DESK_SQL)
            .bind(today)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)
            .and_then(|r| desk_counts(&r).map_err(db))?;
        tx.commit().await.map_err(db)?;
        let pick = |code: &str| {
            positions
                .iter()
                .find(|p| p.commodity_code == code)
                .cloned()
                .ok_or_else(|| Error::new(ErrorCode::Internal, "commodity row missing"))
        };
        Ok(StatusSummary {
            gold: pick("gold")?,
            silver: pick("silver")?,
            desk,
        })
    }

    async fn rows(&self, after: Option<TradeId>, n: u16) -> Result<Vec<PositionRow>, Error> {
        let limit = limit(n)?;
        let mut tx = self.pool.begin().await.map_err(db)?;
        sqlx::query(BEGIN_SQL).execute(&mut *tx).await.map_err(db)?;
        let rows = sqlx::query(POSITIONS_SQL)
            .bind(after.map(TradeId::get))
            .bind(limit)
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?
            .iter()
            .map(position_row)
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        tx.commit().await.map_err(db)?;
        Ok(rows)
    }
}

impl StatusStore for PgStatusStore {
    fn positions<'life0, 'async_trait>(
        &'life0 self,
        after: Option<TradeId>,
        limit: u16,
    ) -> StoreFuture<'async_trait, Vec<PositionRow>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.rows(after, limit))
    }

    fn summary<'life0, 'async_trait>(&'life0 self) -> StoreFuture<'async_trait, StatusSummary>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.read_summary())
    }
}

/// One [`POSITIONS_SQL`] row.
fn position_row(r: &PgRow) -> Result<PositionRow, sqlx::Error> {
    Ok(PositionRow {
        trade_id: TradeId::new(r.try_get("trade_id")?),
        trade_ref: r.try_get("ref")?,
        version: Version::new(r.try_get("version")?),
        qty: r.try_get("qty")?,
        delivered_qty: r.try_get("delivered_qty")?,
        pending: r.try_get("pending")?,
        status: r.try_get("status")?,
    })
}

/// One [`POSITIONS_SUMMARY_SQL`] row.
fn commodity_position(r: &PgRow) -> Result<CommodityPosition, sqlx::Error> {
    Ok(CommodityPosition {
        commodity_code: r.try_get("code")?,
        unit_code: r.try_get("base_unit")?,
        sales_pending: r.try_get("sales")?,
        purchases_pending: r.try_get("purchases")?,
    })
}

/// The [`DESK_SQL`] row.
fn desk_counts(r: &PgRow) -> Result<DeskCounts, sqlx::Error> {
    Ok(DeskCounts {
        sales_count: r.try_get("sales_count")?,
        purchases_count: r.try_get("purchases_count")?,
        awaiting_receipt_count: r.try_get("awaiting_receipt_count")?,
    })
}

/// `d` as `YYYY-MM-DD` text for a `$n::date` parameter.
fn date(d: IstDate) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}
