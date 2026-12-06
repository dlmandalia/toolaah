//! `ReceiptStore` on Postgres (sql/0001 `commodity`, sql/0003 `trade`, `receipt`, `bar`;
//! sql/0007 `bar.brand`, `bar.supplier_party_id`).

use std::collections::HashMap;
use std::sync::Arc;

use smallvec::SmallVec;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use toolaah_ports::{Clock, Commodity, Db, Error, ErrorCode, FieldErr, Param, WriteCtx};
use toolaah_types::{CommodityId, Qty, ReceiptId, TradeId, Version};

use super::map;
use crate::receipt::{NewReceipt, ReceiptContext, ReceiptStore};

/// Receipt storage: trade and commodity reads on the reads pool, the save in one `Db::tx()`.
/// Commodities are seed data, read once by [`load`](Self::load); a changed commodity needs a restart.
#[derive(Clone)]
pub struct PgReceiptStore {
    db: Arc<dyn Db>,
    clock: Arc<dyn Clock>,
    pool: PgPool,
    commodities: Arc<HashMap<CommodityId, Commodity>>,
}

impl PgReceiptStore {
    /// Reads every `commodity` row once into the in-memory map.
    pub async fn load(
        db: Arc<dyn Db>,
        clock: Arc<dyn Clock>,
        pool: PgPool,
    ) -> Result<PgReceiptStore, Error> {
        let rows = sqlx::query(
            "select id, code, name, base_unit, display_dp, package_name, package_qty, \
             weight_tolerance, spot_const_a, spot_const_b, active, version from commodity",
        )
        .fetch_all(&pool)
        .await
        .map_err(map)?;
        let mut commodities = HashMap::with_capacity(rows.len());
        for row in &rows {
            let c = commodity(row).map_err(map)?;
            commodities.insert(c.id, c);
        }
        Ok(PgReceiptStore {
            db,
            clock,
            pool,
            commodities: Arc::new(commodities),
        })
    }
}

fn trade_not_found() -> Error {
    Error::new(ErrorCode::NotFound, "trade not found")
}

fn commodity(row: &PgRow) -> Result<Commodity, sqlx::Error> {
    let mut c = Commodity::new(
        CommodityId::new(row.try_get("id")?),
        row.try_get::<String, _>("code")?,
        row.try_get::<String, _>("name")?,
        row.try_get::<String, _>("base_unit")?,
        Qty::from_e4(row.try_get("weight_tolerance")?),
        row.try_get("active")?,
        Version::new(row.try_get("version")?),
    );
    c.display_dp = row.try_get("display_dp")?;
    c.package_name = row.try_get("package_name")?;
    c.package_qty = row
        .try_get::<Option<i64>, _>("package_qty")?
        .map(Qty::from_e4);
    c.spot_const_a = row.try_get("spot_const_a")?;
    c.spot_const_b = row.try_get("spot_const_b")?;
    Ok(c)
}

impl ReceiptStore for PgReceiptStore {
    fn commodity(&self, id: CommodityId) -> Option<Commodity> {
        self.commodities.get(&id).cloned()
    }

    /// The buy trade by id: its commodity, and `first_seq` 1 as each receipt has its own lot.
    /// `NOT_FOUND` for an unknown id, `VALIDATION` on `trade_id` for a sell or void trade.
    async fn context(&self, _ctx: &WriteCtx, trade_id: TradeId) -> Result<ReceiptContext, Error> {
        let row = sqlx::query("select side, commodity_id, void from trade where id = $1")
            .bind(trade_id.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?
            .ok_or_else(trade_not_found)?;
        let side: String = row.try_get("side").map_err(map)?;
        let void: bool = row.try_get("void").map_err(map)?;
        if side != "buy" || void {
            let mut err = Error::new(ErrorCode::Validation, "trade is not a live buy trade");
            err.fields = SmallVec::from_iter([FieldErr::new("trade_id", "buy trade required")]);
            return Err(err);
        }
        Ok(ReceiptContext {
            trade_id,
            commodity_id: CommodityId::new(row.try_get("commodity_id").map_err(map)?),
            first_seq: 1,
        })
    }

    /// One txn in the lock order trade, receipt, bar (sql/lock_order.txt): the trade `FOR SHARE`
    /// (sql/0209), the receipt, then each bar in lot `R<receipt id>` with the supplier read under
    /// that lock. Every `Err` drops the txn without commit, so nothing is written.
    async fn save(&self, receipt: NewReceipt) -> Result<ReceiptId, Error> {
        let trade = Param::I64(receipt.trade_id.get());
        let mut tx = self.db.tx().await?;
        let supplier = tx
            .fetch_i64(
                "select counterparty_id from trade where id = $1 and side = 'buy' and not void \
                 for share",
                std::slice::from_ref(&trade),
            )
            .await?
            .ok_or_else(trade_not_found)?;
        let commodity_id = tx
            .fetch_i64(
                "select commodity_id from trade where id = $1",
                std::slice::from_ref(&trade),
            )
            .await?
            .ok_or_else(trade_not_found)?;
        if receipt
            .bars
            .iter()
            .any(|b| b.commodity_id.get() != commodity_id)
        {
            return Err(Error::new(
                ErrorCode::VersionStale,
                "trade commodity changed during the receipt",
            ));
        }
        let receipt_id = tx
            .fetch_i64(
                "insert into receipt (trade_id, received_at) \
                 values ($1, timestamptz 'epoch' + $2 * interval '1 microsecond') returning id",
                &[trade, Param::I64(self.clock.now_utc().unix_micros())],
            )
            .await?
            .ok_or_else(|| Error::new(ErrorCode::Internal, "receipt insert returned no id"))?;
        for bar in &receipt.bars {
            tx.execute(
                "insert into bar (commodity_id, lot, seq, bar_no, weight, receipt_id, brand, \
                 supplier_party_id) values ($1, 'R' || $2::text, $3, $4, $5, $2, $6, $7)",
                &[
                    Param::I64(commodity_id),
                    Param::I64(receipt_id),
                    Param::I64(i64::from(bar.seq)),
                    Param::Text(bar.bar_no.clone().into()),
                    Param::I64(bar.weight.e4()),
                    Param::Text(bar.brand.clone().into()),
                    Param::I64(supplier),
                ],
            )
            .await?;
        }
        tx.commit().await?;
        Ok(ReceiptId::new(receipt_id))
    }

    /// Every `bar` row has a non-null `receipt_id`, so a bar row means received (FR-103).
    async fn is_received(&self, commodity_id: CommodityId, bar_no: &str) -> Result<bool, Error> {
        sqlx::query_scalar(
            "select exists (select 1 from bar where commodity_id = $1 and bar_no = $2)",
        )
        .bind(commodity_id.get())
        .bind(bar_no)
        .fetch_one(&self.pool)
        .await
        .map_err(map)
    }
}
