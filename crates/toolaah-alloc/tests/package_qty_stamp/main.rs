//! U2.58 M12 `allocation.package_qty` stamp and commodity r3 CHECK (04-lld/11-delta-v057-data.md
//! §1, T058). Every test name starts with `package_qty_stamp_`; run with
//! `cargo test -p toolaah-alloc -- package_qty_stamp`.
// `Error` is >= 256 bytes by contract (04-lld/00-error-codes §1); allowed in tests (ports README).
#![allow(clippy::result_large_err)]

mod commit;
mod migration;
mod rule;
// The U1.23 commit fakes, shared read-only; this target uses only part of them.
#[allow(dead_code)]
#[path = "../commit/support.rs"]
mod support;

use toolaah_types::Qty;

/// Silver seed package from `contracts/sql/0001_unit_commodity.sql`: 30 kg at 1e-4 kg.
pub const SILVER_SEED_PACKAGE: Qty = Qty::from_e4(300_000);
/// A non-default silver package: 25 kg at 1e-4 kg.
pub const PACKAGE_25KG: Qty = Qty::from_e4(250_000);
