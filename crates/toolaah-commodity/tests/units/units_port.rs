//! `Units` port conformance and typed errors (04-lld/01-budgets-common §4: no panic, every `Err` makes 0 writes).

use std::sync::Arc;

use toolaah_commodity::units::{CommodityUnits, RateBasis, UnitRow};
use toolaah_ports::{Commodity, Error, ErrorCode, UnitQty, Units};
use toolaah_types::{CommodityId, Money, Qty, UnitFactor, Version};

use crate::units_fixtures::{GOLD, SILVER, bases, commodity_rows, g, kg, seed, unit_rows};

// The crate manifest has no `toolaah-ports` `mock` dev-dependency (evidence/U1.9/defects.md D2),
// so the mock is generated here from the same trait with `mockall`.
mockall::mock! {
    pub Units {}
    impl Units for Units {
        fn convert(&self, qty: &UnitQty, to_unit: &str) -> Result<Qty, Error>;
        fn commodity(&self, id: CommodityId) -> Result<Commodity, Error>;
    }
}

/// A caller written only against the port.
fn caller(units: &dyn Units) -> (Result<Qty, Error>, Result<Commodity, Error>) {
    (units.convert(&kg(5_000), "g"), units.commodity(SILVER))
}

#[test]
fn units_implements_port_against_mock() {
    let real: Arc<dyn Units> = Arc::new(seed());
    let silver = commodity_rows("g").remove(0);

    let mut mock = MockUnits::new();
    mock.expect_convert()
        .withf(|q, to| q == &kg(5_000) && to == "g")
        .return_const(Ok(Qty::from_e4(5_000_000)));
    let row = silver.clone();
    mock.expect_commodity()
        .withf(|id| *id == SILVER)
        .returning(move |_| Ok(row.clone()));
    let mocked: Arc<dyn Units> = Arc::new(mock);

    let (rc, rr) = caller(real.as_ref());
    let (mc, mr) = caller(mocked.as_ref());
    assert_eq!(rc, mc);
    assert_eq!(rr, mr);
    assert_eq!(rr.unwrap(), silver);
}

fn new_err(units: Vec<UnitRow>, commodities: Vec<Commodity>, bases: Vec<RateBasis>) -> Error {
    CommodityUnits::new(units, commodities, bases).unwrap_err()
}

fn assert_validation(e: &Error, path: &str) {
    assert_eq!(e.code, ErrorCode::Validation, "{e}");
    assert!(
        e.fields.iter().any(|f| f.path == path),
        "expected field {path}, got {:?}",
        e.fields
    );
}

#[test]
fn units_errors_typed_zero_writes() {
    let units = seed();
    let before = units.clone();

    let e = units
        .convert(&UnitQty::new(Qty::from_e4(1), "oz"), "g")
        .unwrap_err();
    assert_validation(&e, "unit_code");
    let e = units.convert(&g(1), "oz").unwrap_err();
    assert_validation(&e, "to_unit");
    assert_eq!(
        units.convert(&g(1), "kg").unwrap_err().code,
        ErrorCode::Validation
    );
    assert_eq!(
        units.convert(&kg(i64::MAX), "g").unwrap_err().code,
        ErrorCode::Validation
    );

    let unknown = CommodityId::new(404);
    assert_eq!(
        units.commodity(unknown).unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(
        units.unit_in_force(unknown).unwrap_err().code,
        ErrorCode::NotFound
    );
    assert_eq!(
        units
            .value_at_rate(unknown, &g(1), Money::from_paise(1))
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(
        units
            .value_at_rate(GOLD, &g(i64::MAX), Money::from_paise(i64::MAX))
            .unwrap_err()
            .code,
        ErrorCode::Validation
    );
    assert_eq!(
        units
            .value_at_rate(GOLD, &kg(i64::MAX), Money::from_paise(1))
            .unwrap_err()
            .code,
        ErrorCode::Validation
    );
    assert_eq!(units, before);

    let no_basis = CommodityUnits::new(unit_rows(), commodity_rows("g"), Vec::new()).unwrap();
    let nb_before = no_basis.clone();
    assert_eq!(
        no_basis
            .value_at_rate(GOLD, &g(1), Money::from_paise(1))
            .unwrap_err()
            .code,
        ErrorCode::Validation
    );
    assert_eq!(no_basis, nb_before);

    // Requirement 5: each invalid snapshot input.
    let mut dup_units = unit_rows();
    dup_units.push(UnitRow::new("g", UnitFactor::new(1).unwrap()));
    assert_validation(
        &new_err(dup_units, commodity_rows("g"), bases()),
        "units[2].unit_code",
    );

    let mut dup_ids = commodity_rows("g");
    dup_ids.push(Commodity::new(
        GOLD,
        "gold2",
        "Gold 2",
        "g",
        Qty::from_e4(1),
        true,
        Version::INITIAL,
    ));
    assert_validation(&new_err(unit_rows(), dup_ids, bases()), "commodities[2].id");

    assert_validation(
        &new_err(unit_rows(), commodity_rows("oz"), bases()),
        "commodities[1].base_unit",
    );

    let mut bad = bases();
    bad.push(RateBasis::new(CommodityId::new(9), g(1)));
    assert_validation(
        &new_err(unit_rows(), commodity_rows("g"), bad),
        "bases[2].commodity",
    );

    let bad = vec![RateBasis::new(GOLD, UnitQty::new(Qty::from_e4(1), "oz"))];
    assert_validation(
        &new_err(unit_rows(), commodity_rows("g"), bad),
        "bases[0].per.unit_code",
    );

    for v in [0, -1] {
        let bad = vec![RateBasis::new(GOLD, g(v))];
        assert_validation(
            &new_err(unit_rows(), commodity_rows("g"), bad),
            "bases[0].per.value",
        );
    }

    let mut bad = bases();
    bad.push(RateBasis::new(GOLD, kg(1)));
    assert_validation(
        &new_err(unit_rows(), commodity_rows("g"), bad),
        "bases[2].commodity",
    );
}
