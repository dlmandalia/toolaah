//! `PgReadStore`: rows of `v_dashboard_party_period` and `v_pending` (contracts/sql/0100) for
//! `views::ReadViews`, one READ ONLY REPEATABLE READ transaction per call.

use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use toolaah_ports::Error;

use super::error::{db, limit};
use crate::pending_delivery::BEGIN_SQL;
use crate::views::{DashboardKey, DashboardRow, PendingRow, ReadStore, StoreFuture};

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
