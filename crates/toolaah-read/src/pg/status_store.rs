//! `PgStatusStore`: rows of `v_trade_position` (contracts/sql/0105) for `status_sse::StatusReader`,
//! one READ ONLY REPEATABLE READ transaction per call.

use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use toolaah_ports::Error;
use toolaah_types::{TradeId, Version};

use super::error::{db, limit};
use crate::pending_delivery::BEGIN_SQL;
use crate::status_sse::{PositionRow, StatusStore, StoreFuture};

/// Up to `$2` position rows with `trade_id > $1`, all when `$1` is NULL, by `trade_id`.
const POSITIONS_SQL: &str = "SELECT trade_id, ref, version, qty, delivered_qty, pending, status \
     FROM v_trade_position WHERE $1::bigint IS NULL OR trade_id > $1::bigint \
     ORDER BY trade_id LIMIT $2";

/// `StatusStore` over a pool it owns; it writes nothing.
#[derive(Clone, Debug)]
pub struct PgStatusStore {
    pool: PgPool,
}

impl PgStatusStore {
    /// Store over `pool`.
    pub fn new(pool: PgPool) -> PgStatusStore {
        PgStatusStore { pool }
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
