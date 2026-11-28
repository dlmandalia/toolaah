# U1.9 defects (M06 toolaah-commodity units)

## D1: rate basis has no home in the schema or the `Commodity` DTO (CR to M00)

- **What.** FR-77 prices a commodity on its rate basis (gold per 10 g, silver per 1 kg).
  `contracts/sql/0001_unit_commodity.sql` has no rate-basis column on `commodity`, and
  `toolaah_ports::Commodity` (`contracts/ports/src/dto.rs`) has no rate-basis field.
- **What U1.9 did.** The basis is snapshot data: `toolaah_commodity::units::RateBasis
  { commodity, per: UnitQty }`, passed to `CommodityUnits::new`. Production code holds no basis
  value; the 10 g and 1 kg values appear only in test fixtures (`tests/units/units_fixtures.rs`).
- **Question for M00 (CR).** Where should the production rate basis live?
  1. a `commodity` column (e.g. `rate_basis_qty bigint` plus `rate_basis_unit text references unit`),
  2. a Settings snapshot key per commodity (M04), or
  3. a field on the `Commodity` DTO (filled from 1 or 2).
  Until the CR lands, the M04 wiring that builds `CommodityUnits` from the database has no
  source for `bases`.

## D2: `toolaah-commodity` has no `toolaah-ports` `mock` dev-dependency (CR-002 gap)

- **What.** CR-002 (#246) gave every other port crate
  `[dev-dependencies] toolaah-ports = { workspace = true, features = ["mock"] }`;
  `crates/toolaah-commodity/Cargo.toml` did not get it, so `toolaah_ports::MockUnits` is not
  compiled for this crate's tests (spec Requirement 2, second item).
- **What U1.9 did.** The manifest is outside `owned_paths` and was not edited.
  `tests/units/units_port.rs` generates an equivalent `MockUnits` from the same `Units` trait
  with `mockall::mock!` (`mockall` is already a dev-dependency).
- **Ask for M00/merger.** Add the `mock` dev-dependency line to
  `crates/toolaah-commodity/Cargo.toml` (no `Cargo.lock` change: no new package). Tests that use
  `toolaah_ports::MockUnits` directly need it when run with `-p toolaah-commodity`.
