//! ORDER: 25
//! Wires the M06 `Units` and M28 `Ingest` slots (CR-139 / D-619).
//!
//! `Units` is the `CommodityUnits` snapshot `app::start` loaded into `Deps.units` (CR-085
//! `PgUnits`; the same `Arc`, no second load and no query here). Without a snapshot it stays unset
//! (fail closed, as `AllocService` in `stock_alloc.rs`). `Ingest` is the pure
//! [`PassIngest`] over the `toolaah-ingest` readers; it needs no `PgDb`, so it is set with or
//! without one.

use std::sync::Arc;

use crate::state::{Deps, StateBuilder};
use crate::wire::stock_alloc::PassIngest;

/// Sets this unit's port slots; no I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    match &deps.units {
        Some(units) => {
            b.set_units(units.clone());
        }
        None => eprintln!("toolaah-core-bin: Units unset: no units snapshot"),
    }
    b.set_ingest(Arc::new(PassIngest));
}
