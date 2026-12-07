//! ORDER: 20
//! Wires stock and alloc. Seed created by U0.9; owned by U2.05; Postgres slots by U2.00z, U2.00q.
//!
//! Unit row (04-lld/02-w2-wiring §2): `StockService` (M10), `AllocEngine` (M11), `AllocService`
//! (M12), `ExcessLedger` (M13). `AllocEngine` is the M11 `Solver`. With `Deps.pg` present:
//! `ExcessLedger` is the M13 `ExcessLedgerService` over the U2.00e `PgExcessStore` (it runs in the
//! caller's `Tx` and holds no pool); `StockService` is the CR-067 `LazyPgStockService`, which loads
//! its commodity map on the first call; `AllocService` is the U2.00d `PgAllocService` over the same
//! `Solver`, that `ExcessLedger`, an `ExactAliasMatcher`, [`PassIngest`] and an empty M06
//! `CommodityUnits` snapshot. Both run on the `PgDb` reads pool (`PgDb` exposes no writes pool,
//! evidence/U2.00z/defects.md D1). Main has no `Units` loader, so `impact` and `path_b` fail closed
//! with NOT_FOUND until one lands (evidence/U2.00q/defects.md, owner: new CR M06 Units snapshot
//! loader); `commit` and `reallot` do not read `Units`.

use std::sync::Arc;

#[cfg(feature = "postgres")]
use toolaah_alloc::pg::PgAllocService;
use toolaah_alloc_engine::solve::Solver;
#[cfg(feature = "postgres")]
use toolaah_commodity::units::CommodityUnits;
#[cfg(feature = "postgres")]
use toolaah_excess::excess::ExcessLedgerService;
#[cfg(feature = "postgres")]
use toolaah_excess::pg::PgExcessStore;
#[cfg(feature = "postgres")]
use toolaah_party::numbers_alias::ExactAliasMatcher;
use toolaah_ports::{AllotExtract, DocExtract, Ingest, IngestErr};
#[cfg(feature = "postgres")]
use toolaah_stock::pg::LazyPgStockService;

use crate::state::{Deps, StateBuilder};

/// The M28 `Ingest` port over the pure `toolaah-ingest` readers, unchanged (evidence/CR-068/
/// defects.md a).
pub struct PassIngest;

impl Ingest for PassIngest {
    fn doc_extract(&self, file: &[u8]) -> Result<DocExtract, IngestErr> {
        toolaah_ingest::pdf::doc_extract(file)
    }

    fn allot_extract(&self, file: &[u8]) -> Result<AllotExtract, IngestErr> {
        toolaah_ingest::xlsx::allot_extract(file)
    }
}

/// Sets this unit's port slots; no I/O (the pools are lazy).
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    let solver = Arc::new(Solver::new());
    b.set_alloc_engine(solver.clone());
    #[cfg(feature = "postgres")]
    if let Some(pg) = &deps.pg {
        let excess = Arc::new(ExcessLedgerService::new(PgExcessStore::new()));
        b.set_excess_ledger(excess.clone());
        b.set_stock_service(Arc::new(LazyPgStockService::new(
            deps.db.clone(),
            deps.ledger.clone(),
            deps.clock.clone(),
            pg.reads().clone(),
        )));
        match CommodityUnits::new(Vec::new(), Vec::new(), Vec::new()) {
            Ok(units) => {
                b.set_alloc_service(Arc::new(PgAllocService::new(
                    pg.reads().clone(),
                    deps.db.clone(),
                    solver,
                    excess,
                    deps.ledger.clone(),
                    deps.clock.clone(),
                    Arc::new(PassIngest),
                    Arc::new(ExactAliasMatcher::default()),
                    Arc::new(units),
                )));
            }
            Err(e) => eprintln!("toolaah-core-bin: AllocService unset: units snapshot: {e}"),
        }
    }
    #[cfg(not(feature = "postgres"))]
    let _ = (deps, solver);
}
