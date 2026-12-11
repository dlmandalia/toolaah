//! `Units` whose constructor runs no query: the `CommodityUnits` snapshot is read by an explicit
//! async [`PgUnits::load`] (CR-085; the CR-067 `LazyPgStockService` pattern).

use std::sync::{Arc, Mutex, PoisonError};

use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use toolaah_ports::{Commodity, Error, ErrorCode, UnitQty, Units};
use toolaah_types::{CommodityId, Qty, UnitFactor, Version};

use super::map;
use crate::units::{CommodityUnits, UnitRow};

/// Postgres-backed `Units`: answers from the snapshot stored by the first successful `load`.
/// A failed load goes back to that caller and is not kept, so the next `load` queries again; when
/// two first loads race, the first stored snapshot wins. Rate bases have no column yet, so the
/// snapshot has none.
pub struct PgUnits {
    pool: PgPool,
    snapshot: Mutex<Option<Arc<CommodityUnits>>>,
}

impl PgUnits {
    /// Keeps the pool only; runs no query and opens no connection.
    pub fn new(pool: PgPool) -> PgUnits {
        PgUnits {
            pool,
            snapshot: Mutex::new(None),
        }
    }

    /// The stored snapshot, if a load has succeeded. The lock is never held across `.await`.
    pub fn snapshot(&self) -> Option<Arc<CommodityUnits>> {
        self.snapshot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Reads every `unit` and `commodity` row once and stores the snapshot; `Ok` without a query
    /// when one is already stored. `CommodityUnits::new` errors are returned unchanged.
    pub async fn load(&self) -> Result<(), Error> {
        if self.snapshot().is_some() {
            return Ok(());
        }
        let unit_rows = sqlx::query("select unit_code, to_gram from unit order by unit_code")
            .fetch_all(&self.pool)
            .await
            .map_err(map)?;
        let commodity_rows = sqlx::query(
            "select id, code, name, base_unit, display_dp, package_name, package_qty, \
             weight_tolerance, spot_const_a, spot_const_b, active, version from commodity \
             order by id",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map)?;
        let mut units = Vec::with_capacity(unit_rows.len());
        for row in &unit_rows {
            units.push(unit(row)?);
        }
        let mut commodities = Vec::with_capacity(commodity_rows.len());
        for row in &commodity_rows {
            commodities.push(commodity(row).map_err(map)?);
        }
        let loaded = Arc::new(CommodityUnits::new(units, commodities, Vec::new())?);
        let mut slot = self.snapshot.lock().unwrap_or_else(PoisonError::into_inner);
        slot.get_or_insert(loaded);
        Ok(())
    }
}

/// One `unit` row; a non-positive `to_gram` is `INTERNAL` (the data is wrong, not the request).
fn unit(row: &PgRow) -> Result<UnitRow, Error> {
    let code: String = row.try_get("unit_code").map_err(map)?;
    let to_gram: i64 = row.try_get("to_gram").map_err(map)?;
    let factor = UnitFactor::new(to_gram)
        .map_err(|_| Error::new(ErrorCode::Internal, "unit to_gram is not positive"))?;
    Ok(UnitRow::new(code, factor))
}

/// One `commodity` row, mapped as `toolaah-stock`'s `PgReceiptStore` maps it.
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

fn not_loaded() -> Error {
    Error::new(ErrorCode::Busy, "units not loaded yet; retry")
}

/// `BUSY` until `load` has succeeded; these sync methods cannot load the snapshot.
impl Units for PgUnits {
    fn convert(&self, qty: &UnitQty, to_unit: &str) -> Result<Qty, Error> {
        match self.snapshot() {
            Some(units) => units.convert(qty, to_unit),
            None => Err(not_loaded()),
        }
    }

    fn commodity(&self, id: CommodityId) -> Result<Commodity, Error> {
        match self.snapshot() {
            Some(units) => units.commodity(id),
            None => Err(not_loaded()),
        }
    }
}
