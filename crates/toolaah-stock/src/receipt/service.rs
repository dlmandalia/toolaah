//! Receipt flow with the `StockService` receipt and tolerance signatures (03-hld-modules §2 M10).

use smallvec::SmallVec;
use toolaah_ports::{BarIn, Commodity, Error, ErrorCode, FieldErr, UnitQty, WriteCtx};
use toolaah_types::{CommodityId, ReceiptId, TradeId};

use super::store::{NewBar, NewReceipt, ReceiptStore};

/// Receipt, tolerance and stock check over a `ReceiptStore`.
pub struct ReceiptService<S: ReceiptStore> {
    store: S,
}

fn fail(code: ErrorCode, detail: &'static str, fields: SmallVec<[FieldErr; 4]>) -> Error {
    let mut err = Error::new(code, detail);
    err.fields = fields;
    err
}

fn unknown_commodity() -> Error {
    Error::new(ErrorCode::NotFound, "commodity unknown")
}

/// FR-15: `weight` is declared minus received, in the commodity base unit; the limit is inclusive.
fn within(commodity: &Commodity, weight: &UnitQty) -> Result<(), Error> {
    if weight.unit_code != commodity.base_unit {
        let field = FieldErr::new("weight", "unit must be the commodity base unit");
        return Err(fail(
            ErrorCode::Validation,
            "weight unit is not the commodity base unit",
            SmallVec::from_iter([field]),
        ));
    }
    let off = i128::from(weight.value.e4().unsigned_abs());
    if off > i128::from(commodity.weight_tolerance.e4()) {
        return Err(Error::new(
            ErrorCode::WeightTolerance,
            "bar weight outside commodity tolerance",
        ));
    }
    Ok(())
}

impl<S: ReceiptStore> ReceiptService<S> {
    pub fn new(store: S) -> ReceiptService<S> {
        ReceiptService { store }
    }

    /// `POST /receipts`: all bars or none; any error saves nothing (FR-15, FR-51, FR-103). Bar
    /// checks run before any store call; `declared_weight` minus `weight` is held to FR-15.
    pub async fn receipt(
        &self,
        ctx: &WriteCtx,
        trade_id: TradeId,
        bars: Vec<BarIn>,
    ) -> Result<ReceiptId, Error> {
        if bars.is_empty() {
            return Err(Error::new(ErrorCode::Validation, "receipt has no bars"));
        }

        let mut fields = SmallVec::new();
        for (i, bar) in bars.iter().enumerate() {
            if bar.bar_no.trim().is_empty() {
                fields.push(FieldErr::new(
                    format!("bars[{i}].bar_no"),
                    "bar_no required",
                ));
            }
        }
        if !fields.is_empty() {
            return Err(fail(ErrorCode::Validation, "bar_no missing", fields));
        }

        for (i, bar) in bars.iter().enumerate() {
            if bar.brand.as_deref().is_none_or(|b| b.trim().is_empty()) {
                fields.push(FieldErr::new(format!("bars[{i}].brand"), "required"));
            }
        }
        if !fields.is_empty() {
            return Err(fail(ErrorCode::Validation, "brand missing", fields));
        }

        let mut declared = Vec::with_capacity(bars.len());
        for (i, bar) in bars.iter().enumerate() {
            match &bar.declared_weight {
                Some(w) => declared.push(w.clone()),
                None => fields.push(FieldErr::new(
                    format!("bars[{i}].declared_weight"),
                    "required",
                )),
            }
        }
        if !fields.is_empty() {
            return Err(fail(
                ErrorCode::Validation,
                "declared_weight missing",
                fields,
            ));
        }

        let rc = self.store.context(ctx, trade_id).await?;
        let commodity = self
            .store
            .commodity(rc.commodity_id)
            .ok_or_else(unknown_commodity)?;

        for (i, (bar, declared)) in bars.iter().zip(&declared).enumerate() {
            if bar.weight.unit_code != commodity.base_unit
                || declared.unit_code != commodity.base_unit
            {
                fields.push(FieldErr::new(
                    format!("bars[{i}].weight"),
                    "unit must be the commodity base unit",
                ));
            }
        }
        if !fields.is_empty() {
            return Err(fail(
                ErrorCode::Validation,
                "weight unit is not the commodity base unit",
                fields,
            ));
        }

        for (i, (bar, declared)) in bars.iter().zip(&declared).enumerate() {
            let Ok(diff) = declared.value.checked_sub(bar.weight.value) else {
                let field = FieldErr::new(format!("bars[{i}].weight"), "weight out of range");
                return Err(fail(
                    ErrorCode::Validation,
                    "weight out of range",
                    SmallVec::from_iter([field]),
                ));
            };
            match within(
                &commodity,
                &UnitQty::new(diff, commodity.base_unit.as_str()),
            ) {
                Ok(()) => {}
                Err(e) if e.code == ErrorCode::WeightTolerance => fields.push(FieldErr::new(
                    format!("bars[{i}].weight"),
                    "outside commodity tolerance",
                )),
                Err(e) => return Err(e),
            }
        }
        if !fields.is_empty() {
            return Err(fail(
                ErrorCode::WeightTolerance,
                "bar weight outside commodity tolerance",
                fields,
            ));
        }

        let mut new_bars = SmallVec::with_capacity(bars.len());
        for (i, bar) in bars.into_iter().enumerate() {
            let seq = i32::try_from(i)
                .ok()
                .and_then(|i| rc.first_seq.checked_add(i))
                .ok_or_else(|| Error::new(ErrorCode::Validation, "bar seq out of range"))?;
            // Checked above; a bar with no brand never reaches `save`.
            let Some(brand) = bar.brand else {
                return Err(Error::new(ErrorCode::Validation, "brand missing"));
            };
            new_bars.push(NewBar {
                commodity_id: rc.commodity_id,
                seq,
                bar_no: bar.bar_no,
                weight: bar.weight.value,
                brand,
            });
        }
        self.store
            .save(NewReceipt {
                trade_id: rc.trade_id,
                bars: new_bars,
            })
            .await
    }

    /// `WEIGHT_TOLERANCE` if `weight` (declared minus received) exceeds the commodity tolerance (FR-15).
    pub fn tolerance(&self, commodity_id: CommodityId, weight: &UnitQty) -> Result<(), Error> {
        let commodity = self
            .store
            .commodity(commodity_id)
            .ok_or_else(unknown_commodity)?;
        within(&commodity, weight)
    }

    /// True only for a bar on a saved receipt; a DO-only bar no. is never stock (FR-103).
    pub async fn is_stock(&self, commodity_id: CommodityId, bar_no: &str) -> Result<bool, Error> {
        self.store.is_received(commodity_id, bar_no).await
    }
}
