//! ORDER: 20
//! Wires stock and alloc. Seed created by U0.9; owned by U2.05.
//!
//! Unit row (04-lld/02-w2-wiring §2): `StockService` (M10), `AllocEngine` (M11), `AllocService`
//! (M12), `ExcessLedger` (M13). `AllocEngine` is the M11 `Solver`. `StockService`, `AllocService`
//! and `ExcessLedger` stay unset (mock in test, exit 4 in prod): their impls and Db-backed stores
//! belong to U2.00 (evidence/U2.05/defects.md).

use std::sync::Arc;

use toolaah_alloc_engine::solve::Solver;

use crate::state::{Deps, StateBuilder};

/// Sets this unit's port slots; no I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    let _ = deps;
    b.set_alloc_engine(Arc::new(Solver::new()));
}
