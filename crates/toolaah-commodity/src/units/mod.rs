#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_arithmetic
)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]
//! U1.9 M06 `Units` port: exact unit conversion, commodity rows, unit in force and rate-basis
//! valuation over an immutable snapshot (03-hld-modules §2 M06; 02-prd FR-34, FR-38, FR-39,
//! FR-77, FR-97). Units, factors and commodities come only from data (sql/0001 rows); the math is
//! the exact integer helpers in `toolaah-types`. The rate basis is snapshot data too: it has no
//! column or DTO field yet, pending the M00 CR in `evidence/U1.9/defects.md`.

use std::borrow::Cow;

use toolaah_ports::{Commodity, Error, ErrorCode, FieldErr, UnitQty, Units};
use toolaah_types::{CommodityId, ExactMoney, Money, Qty, TypesError, UnitFactor};

/// One `unit` row: code and `to_gram` in 1e-4 g (sql/0001 `unit`; ADR-007).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitRow {
    /// `unit_code` (sql/0001 `unit`).
    pub unit_code: String,
    /// `to_gram` (sql/0001 `unit`).
    pub to_gram: UnitFactor,
}

impl UnitRow {
    /// Builds a unit row (sql/0001 `unit`).
    pub fn new(unit_code: impl Into<String>, to_gram: UnitFactor) -> UnitRow {
        UnitRow {
            unit_code: unit_code.into(),
            to_gram,
        }
    }
}

/// The quantity a commodity's rate is quoted per (FR-77), e.g. 10 g for gold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RateBasis {
    /// Commodity the basis applies to.
    pub commodity: CommodityId,
    /// Quantity and unit one rate covers.
    pub per: UnitQty,
}

impl RateBasis {
    /// Builds a rate basis (FR-77).
    pub fn new(commodity: CommodityId, per: UnitQty) -> RateBasis {
        RateBasis { commodity, per }
    }
}

/// A commodity and the unit in force for it (FR-97).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitInForce {
    /// Commodity id.
    pub commodity: CommodityId,
    /// Its current `base_unit`.
    pub unit_code: String,
}

/// Immutable snapshot of unit rows, commodity rows and rate bases; implements `Units` (M06).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommodityUnits {
    units: Vec<UnitRow>,
    commodities: Vec<Commodity>,
    bases: Vec<RateBasis>,
}

/// `VALIDATION` with one field (04-lld/00-error-codes §1).
fn invalid(detail: &'static str, path: impl Into<Cow<'static, str>>, rule: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, detail);
    e.fields.push(FieldErr::new(path, rule));
    e
}

/// Exact-math failure as `VALIDATION` on the quantity (FR-39: never round).
fn math_err(e: TypesError) -> Error {
    match e {
        TypesError::Inexact => invalid("inexact unit conversion", "value", "exact"),
        TypesError::Overflow => invalid("quantity overflow", "value", "range"),
        TypesError::InvalidFactor => invalid("invalid factor or basis", "value", "positive"),
    }
}

fn not_found() -> Error {
    Error::new(ErrorCode::NotFound, "commodity not found")
}

impl CommodityUnits {
    /// Validates and freezes a snapshot; `VALIDATION` naming the bad entry (no database access).
    pub fn new(
        units: Vec<UnitRow>,
        commodities: Vec<Commodity>,
        bases: Vec<RateBasis>,
    ) -> Result<CommodityUnits, Error> {
        for (i, u) in units.iter().enumerate() {
            if units[..i].iter().any(|o| o.unit_code == u.unit_code) {
                return Err(invalid(
                    "duplicate unit_code",
                    format!("units[{i}].unit_code"),
                    "unique",
                ));
            }
        }
        let known_unit = |code: &str| units.iter().any(|u| u.unit_code == code);
        for (i, c) in commodities.iter().enumerate() {
            if commodities[..i].iter().any(|o| o.id == c.id) {
                return Err(invalid(
                    "duplicate commodity id",
                    format!("commodities[{i}].id"),
                    "unique",
                ));
            }
            if !known_unit(&c.base_unit) {
                return Err(invalid(
                    "unknown base_unit",
                    format!("commodities[{i}].base_unit"),
                    "known_unit",
                ));
            }
        }
        for (i, b) in bases.iter().enumerate() {
            if !commodities.iter().any(|c| c.id == b.commodity) {
                return Err(invalid(
                    "rate basis for unknown commodity",
                    format!("bases[{i}].commodity"),
                    "known_commodity",
                ));
            }
            if bases[..i].iter().any(|o| o.commodity == b.commodity) {
                return Err(invalid(
                    "more than one rate basis for commodity",
                    format!("bases[{i}].commodity"),
                    "unique",
                ));
            }
            if !known_unit(&b.per.unit_code) {
                return Err(invalid(
                    "rate basis in unknown unit",
                    format!("bases[{i}].per.unit_code"),
                    "known_unit",
                ));
            }
            if b.per.value.e4() <= 0 {
                return Err(invalid(
                    "rate basis must be positive",
                    format!("bases[{i}].per.value"),
                    "positive",
                ));
            }
        }
        Ok(CommodityUnits {
            units,
            commodities,
            bases,
        })
    }

    fn factor(&self, code: &str, path: &'static str) -> Result<UnitFactor, Error> {
        self.units
            .iter()
            .find(|u| u.unit_code == code)
            .map(|u| u.to_gram)
            .ok_or_else(|| invalid("unknown unit_code", path, "known_unit"))
    }

    fn row(&self, id: CommodityId) -> Result<&Commodity, Error> {
        self.commodities
            .iter()
            .find(|c| c.id == id)
            .ok_or_else(not_found)
    }

    /// The commodity and its current `base_unit` (FR-97). A `UnitQty` always keeps its own
    /// `unit_code`, so a later base-unit change leaves past records unchanged (FR-38).
    pub fn unit_in_force(&self, id: CommodityId) -> Result<UnitInForce, Error> {
        let c = self.row(id)?;
        Ok(UnitInForce {
            commodity: c.id,
            unit_code: c.base_unit.clone(),
        })
    }

    /// Exact value of `qty` at `rate` per the commodity's `RateBasis` (FR-77): `qty` is converted
    /// exactly to the basis unit, then priced with `toolaah_types::value_at_rate`.
    pub fn value_at_rate(
        &self,
        id: CommodityId,
        qty: &UnitQty,
        rate: Money,
    ) -> Result<ExactMoney, Error> {
        self.row(id)?;
        let basis = self
            .bases
            .iter()
            .find(|b| b.commodity == id)
            .ok_or_else(|| invalid("no rate basis for commodity", "commodity", "rate_basis"))?;
        let converted = Units::convert(self, qty, &basis.per.unit_code)?;
        toolaah_types::value_at_rate(converted, rate, basis.per.value).map_err(math_err)
    }
}

impl Units for CommodityUnits {
    fn convert(&self, qty: &UnitQty, to_unit: &str) -> Result<Qty, Error> {
        let from = self.factor(&qty.unit_code, "unit_code")?;
        let to = self.factor(to_unit, "to_unit")?;
        if qty.unit_code == to_unit {
            return Ok(qty.value);
        }
        qty.value.convert(from, to).map_err(math_err)
    }

    fn commodity(&self, id: CommodityId) -> Result<Commodity, Error> {
        self.row(id).cloned()
    }
}
