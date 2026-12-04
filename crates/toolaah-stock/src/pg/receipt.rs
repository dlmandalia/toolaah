//! `ReceiptStore` on Postgres (sql/0001 `commodity`, sql/0003 `bar`).

use std::collections::HashMap;
use std::sync::Arc;

use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use toolaah_ports::{Commodity, Error, ErrorCode, WriteCtx};
use toolaah_types::{CommodityId, Qty, ReceiptId, Version};

use super::map;
use crate::receipt::{NewReceipt, ReceiptContext, ReceiptStore};

/// Receipt storage over the reads pool. Commodities are seed data, read once by [`load`](Self::load);
/// a changed commodity needs a restart.
#[derive(Clone)]
pub struct PgReceiptStore {
    pool: PgPool,
    commodities: Arc<HashMap<CommodityId, Commodity>>,
}

impl PgReceiptStore {
    /// Reads every `commodity` row once into the in-memory map.
    pub async fn load(pool: PgPool) -> Result<PgReceiptStore, Error> {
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
            pool,
            commodities: Arc::new(commodities),
        })
    }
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

    /// D-1: no table holds a pending receipt's trade, lot, seq or declared weights.
    async fn context(&self, _ctx: &WriteCtx, _bar_count: usize) -> Result<ReceiptContext, Error> {
        Err(Error::new(
            ErrorCode::Internal,
            "receipt context has no source (defect D-1, evidence/U2.00c/defects.md)",
        ))
    }

    /// D-2: `NewBar` has no source for the NOT NULL `bar.brand` and `bar.supplier_party_id`.
    async fn save(&self, _receipt: NewReceipt) -> Result<ReceiptId, Error> {
        Err(Error::new(
            ErrorCode::Internal,
            "bar brand and supplier have no source (defect D-2, evidence/U2.00c/defects.md)",
        ))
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
