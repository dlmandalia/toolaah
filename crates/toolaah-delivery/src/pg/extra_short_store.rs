//! `PgExtraShortStore`: `ExtraShortStore` on sql/0003 `trade` (+ 0209 stamp), in the caller's `Tx`.
//! The EXTRA_BILLED leg is closed: `invoice_line` is not on main (U2.61; evidence/CR-069/defects.md).

use std::sync::Arc;

use async_trait::async_trait;
use toolaah_ports::{Error, ErrorCode, FieldErr, Param, Side, Tx, UnitQty, Units, WriteCtx};
use toolaah_types::{CommodityId, Qty, TradeId, Version};

use crate::extra_short::{ExtraRates, ExtraShortStore, Settlement, TradeRow};

/// Detail of the fixed `VALIDATION` that `extra_rates` and `save` return until U2.61 lands
/// `invoice_line`.
pub const EXTRA_BILLING_CLOSED: &str =
    "extra-weight billing is off until invoice_line lands (U2.61)";
/// Field path of [`EXTRA_BILLING_CLOSED`].
pub const EXTRA_BILLING_FIELD: &str = "delivered";
/// Field rule of [`EXTRA_BILLING_CLOSED`].
pub const EXTRA_BILLING_RULE: &str = "extra_billing_unavailable";

/// Locks the trade row and reads its version; the first and only trade lock.
const LOCK_SQL: &str = "SELECT version::bigint FROM trade WHERE id = $1 FOR UPDATE";

/// The trade's side as the integer [`side_of`] reads; anything else is -1.
const SIDE_SQL: &str = "\
SELECT CASE side WHEN 'buy' THEN 0 WHEN 'sell' THEN 1 ELSE -1 END::bigint FROM trade WHERE id = $1";

const COMMODITY_SQL: &str = "SELECT commodity_id::bigint FROM trade WHERE id = $1";

/// `trade.qty` at 1e-4 of the commodity base unit (sql/0003).
const QTY_SQL: &str = "SELECT qty::bigint FROM trade WHERE id = $1";

const VOID_SQL: &str = "SELECT (CASE WHEN void THEN 1 ELSE 0 END)::bigint FROM trade WHERE id = $1";

/// "Settled" is the 0209 short-close stamp only; no EXTRA_BILLED event can exist on main.
const SETTLED_SQL: &str = "\
SELECT (CASE WHEN closed_short_at IS NOT NULL THEN 1 ELSE 0 END)::bigint FROM trade WHERE id = $1";

/// One base unit at 1e-4: the placeholder `rate_basis`.
const ONE_BASE_UNIT: Qty = Qty::from_e4(10_000);

/// Postgres `ExtraShortStore`. The trade unit is the commodity's `base_unit` from `Units`.
pub struct PgExtraShortStore {
    units: Arc<dyn Units>,
}

impl PgExtraShortStore {
    /// Builds the store over the M06 units snapshot.
    pub fn new(units: Arc<dyn Units>) -> PgExtraShortStore {
        PgExtraShortStore { units }
    }
}

#[async_trait]
impl ExtraShortStore for PgExtraShortStore {
    async fn lock_trade(
        &self,
        tx: &mut Box<dyn Tx>,
        id: TradeId,
    ) -> Result<Option<TradeRow>, Error> {
        let p = [Param::I64(id.get())];
        let Some(version) = tx.fetch_i64(LOCK_SQL, &p).await? else {
            return Ok(None);
        };
        let side = side_of(read(tx, SIDE_SQL, &p).await?)?;
        let commodity = CommodityId::new(read(tx, COMMODITY_SQL, &p).await?);
        let qty = Qty::from_e4(read(tx, QTY_SQL, &p).await?);
        let void = read(tx, VOID_SQL, &p).await? != 0;
        let settled = read(tx, SETTLED_SQL, &p).await? != 0;
        let base_unit = self.units.commodity(commodity)?.base_unit;
        let version = i32::try_from(version)
            .map(Version::new)
            .map_err(|_| internal("trade version out of range"))?;
        Ok(Some(TradeRow {
            id,
            side,
            qty: UnitQty::new(qty, base_unit),
            // Placeholders: only the closed extra leg would use `rate` or `rate_basis` for money.
            // U2.61 replaces them with the trade rate and the FR-77 basis.
            rate: None,
            rate_basis: ONE_BASE_UNIT,
            void,
            settled,
            version,
        }))
    }

    async fn extra_rates(&self, _tx: &mut Box<dyn Tx>, _id: TradeId) -> Result<ExtraRates, Error> {
        Err(extra_billing_closed())
    }

    async fn save(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        _s: &Settlement,
    ) -> Result<(), Error> {
        Err(extra_billing_closed())
    }
}

/// The fixed [`EXTRA_BILLING_CLOSED`] `VALIDATION`; also the refusal of `PgNetFr55`.
pub(crate) fn extra_billing_closed() -> Error {
    let mut e = Error::new(ErrorCode::Validation, EXTRA_BILLING_CLOSED);
    e.fields
        .push(FieldErr::new(EXTRA_BILLING_FIELD, EXTRA_BILLING_RULE));
    e
}

/// A column the locked row must have; no row here is `INTERNAL`.
async fn read(tx: &mut Box<dyn Tx>, sql: &'static str, params: &[Param]) -> Result<i64, Error> {
    tx.fetch_i64(sql, params)
        .await?
        .ok_or_else(|| internal("locked trade row vanished"))
}

fn side_of(v: i64) -> Result<Side, Error> {
    match v {
        0 => Ok(Side::Buy),
        1 => Ok(Side::Sell),
        _ => Err(internal("unknown trade side")),
    }
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}
