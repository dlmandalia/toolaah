//! `PgExcessStore`: `ExcessStore` over `excess_entry` through the caller's `Tx` (sql/0003).
//! `Tx` reads only column 0 as `bigint` and has no NULL param, so `get` reads one column per
//! statement and `insert` has one statement per `reverses_id` case.

use toolaah_ports::{Error, ErrorCode, ExcessEntryIn, Param, Tx};
use toolaah_types::{AllocationId, CommodityId, ExcessEntryId, LegalEntityId, Qty};

use crate::excess::{ExcessEntry, ExcessStore};

const INSERT: &str = "INSERT INTO excess_entry (legal_entity_id, commodity_id, qty_delta, alloc_id) \
     VALUES ($1, $2, $3, $4) RETURNING id";
const INSERT_REVERSAL: &str = "INSERT INTO excess_entry \
     (legal_entity_id, commodity_id, qty_delta, alloc_id, reverses_id) \
     VALUES ($1, $2, $3, $4, $5) RETURNING id";
const LOCK: &str = "SELECT id FROM excess_entry WHERE id = $1 FOR UPDATE";
const LEGAL_ENTITY_ID: &str = "SELECT legal_entity_id FROM excess_entry WHERE id = $1";
const COMMODITY_ID: &str = "SELECT commodity_id FROM excess_entry WHERE id = $1";
const QTY_DELTA: &str = "SELECT qty_delta FROM excess_entry WHERE id = $1";
const ALLOC_ID: &str = "SELECT alloc_id FROM excess_entry WHERE id = $1";
const REVERSES_ID: &str =
    "SELECT reverses_id FROM excess_entry WHERE id = $1 AND reverses_id IS NOT NULL";
const IS_REVERSED: &str = "SELECT 1::bigint FROM excess_entry WHERE reverses_id = $1 LIMIT 1";

/// M13 store on Postgres. Stateless: every call runs in the `Tx` it is given.
#[derive(Clone, Copy, Debug, Default)]
pub struct PgExcessStore;

impl PgExcessStore {
    /// The store.
    pub const fn new() -> PgExcessStore {
        PgExcessStore
    }
}

impl ExcessStore for PgExcessStore {
    async fn insert(
        &self,
        tx: &mut Box<dyn Tx>,
        entry: ExcessEntryIn,
        reverses_id: Option<ExcessEntryId>,
    ) -> Result<ExcessEntryId, Error> {
        let le = Param::I64(entry.legal_entity_id.get());
        let commodity = Param::I64(entry.commodity_id.get());
        let qty = Param::I64(entry.qty_delta.e4());
        let alloc = Param::I64(entry.alloc_id.get());
        let id = match reverses_id {
            None => tx.fetch_i64(INSERT, &[le, commodity, qty, alloc]).await?,
            Some(r) => {
                let params = [le, commodity, qty, alloc, Param::I64(r.get())];
                tx.fetch_i64(INSERT_REVERSAL, &params).await?
            }
        };
        id.map(ExcessEntryId::new)
            .ok_or_else(|| Error::new(ErrorCode::Internal, "excess_entry insert returned no id"))
    }

    async fn get(
        &self,
        tx: &mut Box<dyn Tx>,
        id: ExcessEntryId,
    ) -> Result<Option<ExcessEntry>, Error> {
        let key = [Param::I64(id.get())];
        if tx.fetch_i64(LOCK, &key).await?.is_none() {
            return Ok(None);
        }
        let legal_entity_id = column(tx, LEGAL_ENTITY_ID, &key).await?;
        let commodity_id = column(tx, COMMODITY_ID, &key).await?;
        let qty_delta = column(tx, QTY_DELTA, &key).await?;
        let alloc_id = column(tx, ALLOC_ID, &key).await?;
        let reverses_id = tx.fetch_i64(REVERSES_ID, &key).await?;
        Ok(Some(ExcessEntry {
            id,
            legal_entity_id: LegalEntityId::new(legal_entity_id),
            commodity_id: CommodityId::new(commodity_id),
            qty_delta: Qty::from_e4(qty_delta),
            alloc_id: AllocationId::new(alloc_id),
            reverses_id: reverses_id.map(ExcessEntryId::new),
        }))
    }

    async fn is_reversed(&self, tx: &mut Box<dyn Tx>, id: ExcessEntryId) -> Result<bool, Error> {
        let hit = tx.fetch_i64(IS_REVERSED, &[Param::I64(id.get())]).await?;
        Ok(hit.is_some())
    }
}

/// A non-null column of a row `get` has already locked; a missing row is `INTERNAL`.
async fn column(tx: &mut Box<dyn Tx>, sql: &'static str, key: &[Param]) -> Result<i64, Error> {
    tx.fetch_i64(sql, key)
        .await?
        .ok_or_else(|| Error::new(ErrorCode::Internal, "locked excess_entry row vanished"))
}
