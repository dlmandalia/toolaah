//! ORDER: 20
//! Wires stock and alloc. Seed created by U0.9; owned by U2.05; Postgres slots by U2.00z.
//!
//! Unit row (04-lld/02-w2-wiring §2): `StockService` (M10), `AllocEngine` (M11), `AllocService`
//! (M12), `ExcessLedger` (M13). `AllocEngine` is the M11 `Solver`. `ExcessLedger` is the M13
//! `ExcessLedgerService` over the U2.00e `PgExcessStore` (it runs in the caller's `Tx` and holds no
//! pool), set only when `Deps.pg` is present. Still unset (mock in test, exit 4 in prod;
//! evidence/U2.00z/remaining.md): `StockService` (CR-067 landed `LazyPgStockService`; core-bin
//! wiring U2.00q #617) and `AllocService` (`Ingest` adapter, evidence/CR-068/defects.md a;
//! core-bin wiring U2.00q #617).

use std::sync::Arc;

use toolaah_alloc_engine::solve::Solver;
#[cfg(feature = "postgres")]
use toolaah_excess::excess::ExcessLedgerService;
#[cfg(feature = "postgres")]
use toolaah_excess::pg::PgExcessStore;

use crate::state::{Deps, StateBuilder};

/// Sets this unit's port slots; no I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    b.set_alloc_engine(Arc::new(Solver::new()));
    #[cfg(feature = "postgres")]
    if deps.pg.is_some() {
        b.set_excess_ledger(Arc::new(ExcessLedgerService::new(PgExcessStore::new())));
    }
    #[cfg(not(feature = "postgres"))]
    let _ = deps;
}
