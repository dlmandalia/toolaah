//! `PgReadStore`: rows of `v_dashboard_party_period` and `v_pending` (contracts/sql/0100) for
//! `views::ReadViews`, one READ ONLY REPEATABLE READ transaction per call.
//!
//! CR-224 `attention` reads the Overview's attention figures from `trade`, `trade_delivery_v`
//! (contracts/sql/0216), `party`, `commodity` and `sheet_old_excess_note` (0232) in one such
//! transaction: four static SELECTs with the cursor and limit bound.

use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use toolaah_ports::Error;

use super::error::{db, limit};
use crate::pending_delivery::BEGIN_SQL;
use crate::views::{
    Attention, DashboardKey, DashboardRow, DeliveryReadyRow, PendingRow, ReadStore, StoreFuture,
};

/// Up to `$3` dashboard rows with `(period, counterparty_id)` after `($1, $2)`, all when `$1` is
/// NULL, in key order.
const DASHBOARD_SQL: &str = "SELECT counterparty_id, period, net_qty, net_value_paise, \
     unpriced_count FROM v_dashboard_party_period \
     WHERE $1::text IS NULL OR (period, counterparty_id) > ($1::text, $2::bigint) \
     ORDER BY period, counterparty_id LIMIT $3";

/// Up to `$2` pending rows with `trade_id > $1`, all when `$1` is NULL, by `trade_id`.
const PENDING_SQL: &str = "SELECT trade_id, ref, side, counterparty_id, commodity_id, trade_day, \
     promised_date, qty, delivered_qty, pending, status FROM v_pending \
     WHERE $1::bigint IS NULL OR trade_id > $1::bigint ORDER BY trade_id LIMIT $2";

/// Non-void trades with `price_state = 'OPEN_UNPRICED'` (CR-224 `rate_pending.booking_count`).
const RATE_PENDING_SQL: &str =
    "SELECT count(*) FROM trade WHERE NOT void AND price_state = 'OPEN_UNPRICED'";

/// Up to `$2` non-void sell trades with `unallocated > 0`, `pending > 0` and not `closed_short`,
/// with `id > $1` (all when `$1` is NULL), by `id` (CR-224 `delivery_ready`).
const DELIVERY_READY_SQL: &str = "SELECT t.id, t.ref, p.display_name, v.unallocated, c.code, \
     c.base_unit FROM trade t JOIN trade_delivery_v v ON v.trade_id = t.id \
     JOIN party p ON p.id = t.counterparty_id JOIN commodity c ON c.id = t.commodity_id \
     WHERE NOT t.void AND t.side = 'sell' AND v.unallocated > 0 AND v.pending > 0 \
     AND NOT v.closed_short AND ($1::bigint IS NULL OR t.id > $1::bigint) ORDER BY t.id LIMIT $2";

/// Uncleared old-sheet excess notes (CR-224 `stock_import.import_count`).
const STOCK_IMPORT_SQL: &str = "SELECT count(*) FROM sheet_old_excess_note WHERE NOT cleared";

/// The distinct `commodity` values of the uncleared notes (CR-224 `stock_import.detail`).
const STOCK_COMMODITIES_SQL: &str =
    "SELECT DISTINCT commodity FROM sheet_old_excess_note WHERE NOT cleared";

/// `ReadStore` over a pool it owns; it writes nothing.
#[derive(Clone, Debug)]
pub struct PgReadStore {
    pool: PgPool,
}

impl PgReadStore {
    /// Store over `pool`.
    pub fn new(pool: PgPool) -> PgReadStore {
        PgReadStore { pool }
    }

    async fn dashboard(
        &self,
        after: Option<DashboardKey>,
        n: usize,
    ) -> Result<Vec<DashboardRow>, Error> {
        let limit = limit(n)?;
        let (period, counterparty) = match after {
            Some(k) => (Some(k.period), Some(k.counterparty_id)),
            None => (None, None),
        };
        let mut tx = self.pool.begin().await.map_err(db)?;
        sqlx::query(BEGIN_SQL).execute(&mut *tx).await.map_err(db)?;
        let rows = sqlx::query(DASHBOARD_SQL)
            .bind(period)
            .bind(counterparty)
            .bind(limit)
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?
            .iter()
            .map(dashboard_row)
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        tx.commit().await.map_err(db)?;
        Ok(rows)
    }

    async fn pending(&self, after: Option<i64>, n: usize) -> Result<Vec<PendingRow>, Error> {
        let limit = limit(n)?;
        let mut tx = self.pool.begin().await.map_err(db)?;
        sqlx::query(BEGIN_SQL).execute(&mut *tx).await.map_err(db)?;
        let rows = sqlx::query(PENDING_SQL)
            .bind(after)
            .bind(limit)
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?
            .iter()
            .map(pending_row)
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        tx.commit().await.map_err(db)?;
        Ok(rows)
    }

    async fn attention_figures(
        &self,
        after_delivery: Option<i64>,
        n: usize,
    ) -> Result<Attention, Error> {
        let limit = limit(n)?;
        let mut tx = self.pool.begin().await.map_err(db)?;
        sqlx::query(BEGIN_SQL).execute(&mut *tx).await.map_err(db)?;
        let rate_pending_count: i64 = sqlx::query_scalar(RATE_PENDING_SQL)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
        let delivery_ready = sqlx::query(DELIVERY_READY_SQL)
            .bind(after_delivery)
            .bind(limit)
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?
            .iter()
            .map(delivery_ready_row)
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        let stock_import_count: i64 = sqlx::query_scalar(STOCK_IMPORT_SQL)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
        let stock_import_commodities: Vec<String> = sqlx::query_scalar(STOCK_COMMODITIES_SQL)
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?;
        tx.commit().await.map_err(db)?;
        Ok(Attention {
            rate_pending_count,
            delivery_ready,
            stock_import_count,
            stock_import_commodities,
        })
    }
}

impl ReadStore for PgReadStore {
    fn dashboard_rows<'life0, 'async_trait>(
        &'life0 self,
        after: Option<DashboardKey>,
        n: usize,
    ) -> StoreFuture<'async_trait, Vec<DashboardRow>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.dashboard(after, n))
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
        Box::pin(self.pending(after, n))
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
        Box::pin(self.attention_figures(after_delivery, n))
    }
}

/// One [`DASHBOARD_SQL`] row.
fn dashboard_row(r: &PgRow) -> Result<DashboardRow, sqlx::Error> {
    Ok(DashboardRow {
        counterparty_id: r.try_get("counterparty_id")?,
        period: r.try_get("period")?,
        net_qty: r.try_get("net_qty")?,
        net_value_paise: r.try_get("net_value_paise")?,
        unpriced_count: r.try_get("unpriced_count")?,
    })
}

/// One [`PENDING_SQL`] row.
fn pending_row(r: &PgRow) -> Result<PendingRow, sqlx::Error> {
    Ok(PendingRow {
        trade_id: r.try_get("trade_id")?,
        r#ref: r.try_get("ref")?,
        side: r.try_get("side")?,
        counterparty_id: r.try_get("counterparty_id")?,
        commodity_id: r.try_get("commodity_id")?,
        trade_day: r.try_get("trade_day")?,
        promised_date: r.try_get("promised_date")?,
        qty: r.try_get("qty")?,
        delivered_qty: r.try_get("delivered_qty")?,
        pending: r.try_get("pending")?,
        status: r.try_get("status")?,
    })
}

/// One [`DELIVERY_READY_SQL`] row.
fn delivery_ready_row(r: &PgRow) -> Result<DeliveryReadyRow, sqlx::Error> {
    Ok(DeliveryReadyRow {
        trade_id: r.try_get("id")?,
        delivery_ref: r.try_get("ref")?,
        party_name: r.try_get("display_name")?,
        unallocated: r.try_get("unallocated")?,
        commodity_code: r.try_get("code")?,
        unit_code: r.try_get("base_unit")?,
    })
}
