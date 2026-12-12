#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_arithmetic
)]
//! `PgTradeView`: the trade's qty and commodity, then its live bars, in one READ ONLY REPEATABLE
//! READ transaction. Every statement is a static string with bound values. An unknown trade is
//! `NOT_FOUND`; any database failure is `INTERNAL` "database error" with no DB message, SQL text
//! or bound value.

use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use toolaah_ports::{Commodity, Error, ErrorCode, UnitQty};
use toolaah_types::{BarId, CommodityId, Qty, TradeId, Version};

use super::{AllottedBar, TradeStockView, build};
use crate::pending_delivery::BEGIN_SQL;

/// The trade's `qty` and every `Commodity` column of its commodity; `$1` is the trade id.
const TRADE_SQL: &str = "SELECT t.qty, c.id, c.code, c.name, c.base_unit, c.display_dp, \
     c.package_name, c.package_qty, c.weight_tolerance, c.spot_const_a, c.spot_const_b, c.active, \
     c.version FROM trade t JOIN commodity c ON c.id = t.commodity_id WHERE t.id = $1";

/// Bars with a live (`state <> 'REVERSED'`) allocation to trade `$1`, weight in the bar's
/// commodity base unit, by `bar.id`.
const BARS_SQL: &str = "SELECT b.id, b.bar_no, b.weight, c.base_unit FROM allocation a \
     JOIN bar b ON b.id = a.bar_id JOIN commodity c ON c.id = b.commodity_id \
     WHERE a.trade_id = $1 AND a.state <> 'REVERSED' ORDER BY b.id";

/// Trade stock view over a pool it owns.
#[derive(Clone, Debug)]
pub struct PgTradeView {
    pool: PgPool,
}

impl PgTradeView {
    /// View over `pool`.
    pub fn new(pool: PgPool) -> PgTradeView {
        PgTradeView { pool }
    }

    /// The peti count and live bars of trade `id`, or `NOT_FOUND`.
    pub async fn get(&self, id: TradeId) -> Result<TradeStockView, Error> {
        let mut tx = self.pool.begin().await.map_err(db)?;
        sqlx::query(BEGIN_SQL).execute(&mut *tx).await.map_err(db)?;
        let row = sqlx::query(TRADE_SQL)
            .bind(id.get())
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "trade not found"))?;
        let (qty, commodity) = trade_row(&row).map_err(db)?;
        let bars = sqlx::query(BARS_SQL)
            .bind(id.get())
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?
            .iter()
            .map(bar_row)
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        tx.commit().await.map_err(db)?;
        build(&commodity, qty, bars)
    }
}

/// Any sqlx failure, with nothing of it kept.
fn db(_: sqlx::Error) -> Error {
    Error::new(ErrorCode::Internal, "database error")
}

/// `qty` and the commodity of one [`TRADE_SQL`] row.
fn trade_row(r: &PgRow) -> Result<(Qty, Commodity), sqlx::Error> {
    let mut c = Commodity::new(
        CommodityId::new(r.try_get("id")?),
        r.try_get::<String, _>("code")?,
        r.try_get::<String, _>("name")?,
        r.try_get::<String, _>("base_unit")?,
        Qty::from_e4(r.try_get("weight_tolerance")?),
        r.try_get("active")?,
        Version::new(r.try_get("version")?),
    );
    c.display_dp = r.try_get("display_dp")?;
    c.package_name = r.try_get("package_name")?;
    c.package_qty = r
        .try_get::<Option<i64>, _>("package_qty")?
        .map(Qty::from_e4);
    c.spot_const_a = r.try_get("spot_const_a")?;
    c.spot_const_b = r.try_get("spot_const_b")?;
    Ok((Qty::from_e4(r.try_get("qty")?), c))
}

/// One [`BARS_SQL`] row.
fn bar_row(r: &PgRow) -> Result<AllottedBar, sqlx::Error> {
    Ok(AllottedBar {
        bar_id: BarId::new(r.try_get("id")?),
        bar_no: r.try_get("bar_no")?,
        weight: UnitQty::new(
            Qty::from_e4(r.try_get("weight")?),
            r.try_get::<String, _>("base_unit")?,
        ),
    })
}

#[cfg(test)]
mod tests {
    use toolaah_ports::ErrorCode;

    use super::db;

    #[test]
    fn trade_view_pg_db_error_is_internal_without_detail() {
        let err = db(sqlx::Error::Protocol("SELECT secret FROM trade".to_owned()));
        assert_eq!(err.code, ErrorCode::Internal);
        assert_eq!(err.detail, "database error");
        assert!(!format!("{err:?}").contains("SELECT"));
    }
}
