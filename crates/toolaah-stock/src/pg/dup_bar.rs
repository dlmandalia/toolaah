//! `DupBarStore` on Postgres (sql/0003 `bar`; sql/0007_bar_brand.sql).

use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use toolaah_ports::{Error, ErrorCode, Param, Tx, UtcTime};
use toolaah_types::{BarId, CommodityId, PartyId, Version};

use super::{LOCK_BAR, map};
use crate::dup_bar::{DupBarRow, DupBarStore};

/// Duplicate-bar reads and writes: locks and writes in the caller's `Tx`, reads on the reads pool.
pub struct PgDupBarStore {
    pool: PgPool,
}

impl PgDupBarStore {
    pub fn new(pool: PgPool) -> PgDupBarStore {
        PgDupBarStore { pool }
    }
}

fn dup_row(row: &PgRow) -> Result<DupBarRow, sqlx::Error> {
    Ok(DupBarRow {
        id: BarId::new(row.try_get("id")?),
        commodity_id: CommodityId::new(row.try_get("commodity_id")?),
        supplier_party_id: PartyId::new(row.try_get("supplier_party_id")?),
        brand: row.try_get("brand")?,
        brand_norm: row.try_get("brand_norm")?,
        bar_no: row.try_get("bar_no")?,
        distinct_of: row
            .try_get::<Option<i64>, _>("distinct_of")?
            .map(BarId::new),
        version: Version::new(row.try_get("version")?),
    })
}

impl DupBarStore for PgDupBarStore {
    async fn load_for_update(
        &self,
        tx: &mut Box<dyn Tx>,
        id: BarId,
    ) -> Result<Option<DupBarRow>, Error> {
        if tx
            .fetch_i64(LOCK_BAR, &[Param::I64(id.get())])
            .await?
            .is_none()
        {
            return Ok(None);
        }
        let row = sqlx::query(
            "select id, commodity_id, supplier_party_id, brand, brand_norm, bar_no, distinct_of, \
             version from bar where id = $1",
        )
        .bind(id.get())
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?
        .ok_or_else(|| {
            Error::new(
                ErrorCode::Internal,
                "locked bar not found on the reads pool",
            )
        })?;
        dup_row(&row).map(Some).map_err(map)
    }

    async fn list_matches(
        &self,
        _tx: &mut Box<dyn Tx>,
        bar: &DupBarRow,
    ) -> Result<Vec<DupBarRow>, Error> {
        let Some(bar_no) = &bar.bar_no else {
            return Ok(Vec::new());
        };
        let rows = sqlx::query(
            "select id, commodity_id, supplier_party_id, brand, brand_norm, bar_no, distinct_of, \
             version from bar where supplier_party_id = $1 and brand_norm = $2 and bar_no = $3 \
             and id <> $4 order by id",
        )
        .bind(bar.supplier_party_id.get())
        .bind(&bar.brand_norm)
        .bind(bar_no)
        .bind(bar.id.get())
        .fetch_all(&self.pool)
        .await
        .map_err(map)?;
        rows.iter()
            .map(dup_row)
            .collect::<Result<_, _>>()
            .map_err(map)
    }

    async fn set_distinct_of(
        &self,
        tx: &mut Box<dyn Tx>,
        id: BarId,
        distinct_of: BarId,
        expected: Version,
        next: Version,
        at: UtcTime,
    ) -> Result<bool, Error> {
        let n = tx
            .execute(
                "update bar set distinct_of = $2, version = $4, \
                 updated_at = timestamptz 'epoch' + $5 * interval '1 microsecond' \
                 where id = $1 and version = $3",
                &[
                    Param::I64(id.get()),
                    Param::I64(distinct_of.get()),
                    Param::I64(i64::from(expected.get())),
                    Param::I64(i64::from(next.get())),
                    Param::I64(at.unix_micros()),
                ],
            )
            .await?;
        match n {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::new(
                ErrorCode::Internal,
                "bar update hit more than one row",
            )),
        }
    }
}
