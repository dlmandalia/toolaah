//! `total` (FR-70) and `more` (FR-71) over a [`TotalMoreStore`].
// The port fixes `Result<Trade, Error>` and `Error` is >= 256 bytes (04-lld/00-error-codes §1),
// as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use toolaah_ports::{Error, ErrorCode, FieldErr, Trade, TradeCreate, UnitQty, WriteCtx};
use toolaah_types::{Qty, TradeId, Version};

use super::store::{SetQty, StoredTrade, TotalMoreStore};

/// `TradeService::total` / `more` logic over a store; the integrator's `impl TradeService`
/// delegates here.
#[derive(Debug)]
pub struct TotalMore<S: TotalMoreStore> {
    store: S,
}

impl<S: TotalMoreStore> TotalMore<S> {
    /// Wraps a store.
    pub fn new(store: S) -> TotalMore<S> {
        TotalMore { store }
    }

    /// `Total N`: add the missing balance up to `peti`; never reduces (FR-70).
    pub async fn total(
        &self,
        _ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        peti: u32,
    ) -> Result<Trade, Error> {
        if peti == 0 {
            return Err(invalid("peti", "positive", "peti must be at least 1"));
        }
        let row = self.load(id).await?;
        if row.trade.version != expected {
            return Err(Error::new(ErrorCode::VersionStale, "trade version changed"));
        }
        let target = live_target(&row, peti)?;
        let booked = row.trade.qty.value;
        if target < booked {
            return Err(invalid(
                "peti",
                "not_below_booked",
                "Total N is below the booked quantity",
            ));
        }
        if target == booked {
            return Ok(row.trade);
        }
        if expected.next().is_err() {
            return Err(Error::new(ErrorCode::Internal, "trade version overflow"));
        }
        match self.store.set_qty(id, expected, target, peti).await? {
            SetQty::Updated(trade) => Ok(*trade),
            SetQty::Stale => Err(Error::new(ErrorCode::VersionStale, "trade version changed")),
        }
    }

    /// `N more` / `another N`: a new trade like `id` for `peti`; `id` is not changed (FR-71).
    pub async fn more(&self, _ctx: &WriteCtx, id: TradeId, peti: u32) -> Result<Trade, Error> {
        if peti == 0 {
            return Err(invalid("peti", "positive", "peti must be at least 1"));
        }
        let row = self.load(id).await?;
        let qty = live_target(&row, peti)?;
        let src = row.trade;
        let mut body = TradeCreate::new(
            src.side,
            src.pricing_type,
            src.trade_type,
            src.counterparty_id,
            src.commodity_id,
            UnitQty::new(qty, src.qty.unit_code),
        );
        body.premium_paise = src.premium_paise;
        body.mcx_paise = src.mcx_paise;
        body.gst_incl_price_paise = src.gst_incl_price_paise;
        body.duty_inr_per_unit_paise = src.duty_inr_per_unit_paise;
        body.spot_usd_oz_e4 = src.spot_usd_oz_e4;
        body.spot_prem_usd_oz_e4 = src.spot_prem_usd_oz_e4;
        body.fx_usd_inr_e4 = src.fx_usd_inr_e4;
        body.promised_date = src.promised_date;
        self.store.insert(body).await
    }

    async fn load(&self, id: TradeId) -> Result<StoredTrade, Error> {
        self.store
            .read(id)
            .await?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "trade not found"))
    }
}

/// `peti × package_qty` for a live trade: `VALIDATION` on a void trade, no peti size, or overflow.
fn live_target(row: &StoredTrade, peti: u32) -> Result<Qty, Error> {
    if row.void {
        return Err(invalid("id", "not_void", "trade is cancelled"));
    }
    let size = row
        .package_qty
        .ok_or_else(|| invalid("peti", "package_size", "commodity has no peti size"))?;
    i64::from(peti)
        .checked_mul(size.e4())
        .map(Qty::from_e4)
        .ok_or_else(|| invalid("peti", "overflow", "peti quantity overflows"))
}

fn invalid(path: &'static str, rule: &'static str, detail: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, detail);
    err.fields.push(FieldErr::new(path, rule));
    err
}
