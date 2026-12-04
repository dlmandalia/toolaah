//! ORDER: 10
//! Wires trades and parties. Seed created by U0.9; owned by U2.04.
//!
//! Unit row (04-lld/02-w2-wiring §2): `TradeService` (M09), `PartyService` + `AliasMatcher` (M05),
//! `Pricing` (M07), `Tax` (M08). `AliasMatcher` is the M05 `ExactAliasMatcher` over an empty
//! snapshot (no I/O at wire time) and `Tax` is the M08 `TaxCalc`. `TradeService`, `PartyService`
//! and `Pricing` stay unset (mock in test, exit 4 in prod): their impls and Db-backed stores belong
//! to the wave integrator U2.00 (evidence/U2.04/defects.md).

use std::sync::Arc;

use toolaah_party::numbers_alias::ExactAliasMatcher;
use toolaah_tax::tax::TaxCalc;

use crate::state::{Deps, StateBuilder};

/// Sets this unit's port slots from `deps`; no I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    // Neither merged impl reads `deps`; the U2.00 impls will.
    let _ = deps;
    b.set_alias_matcher(Arc::new(ExactAliasMatcher::default()));
    b.set_tax(Arc::new(TaxCalc));
}
