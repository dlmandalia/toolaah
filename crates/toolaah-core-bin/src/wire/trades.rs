//! ORDER: 10
//! Wires trades and parties. Seed created by U0.9; owned by U2.04; Postgres slots by U2.00z.
//!
//! Unit row (04-lld/02-w2-wiring §2): `TradeService` (M09), `PartyService` + `AliasMatcher` (M05),
//! `Pricing` (M07), `Tax` (M08). `AliasMatcher` is the M05 `ExactAliasMatcher` over an empty
//! snapshot (no I/O at wire time), `Pricing` is the M07 `PriceCalc` (CR-109) and `Tax` is the M08
//! `TaxCalc`. `PartyService` is the U2.00a `PgPartyService` on the `PgDb` reads pool (`PgDb`
//! exposes no writes pool, evidence/U2.00z/defects.md D1), set only when `Deps.pg` is present.
//! Still unset (mock in test, exit 4 in prod; evidence/U2.00q/remaining.md): `TradeService`
//! (`PgTrade::new` needs an `Idem`, and main has no Postgres `ClaimStore`; the in-memory claim
//! store is never the prod `Idem`; owner: new CR, a Postgres `ClaimStore` in `toolaah-idem`).

use std::sync::Arc;

use toolaah_party::numbers_alias::ExactAliasMatcher;
#[cfg(feature = "postgres")]
use toolaah_party::pg::PgPartyService;
use toolaah_pricing::calc::PriceCalc;
use toolaah_tax::tax::TaxCalc;

use crate::state::{Deps, StateBuilder};

/// Sets this unit's port slots from `deps`; no I/O (the pools are lazy).
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    b.set_alias_matcher(Arc::new(ExactAliasMatcher::default()));
    b.set_pricing(Arc::new(PriceCalc));
    b.set_tax(Arc::new(TaxCalc));
    #[cfg(feature = "postgres")]
    if let Some(pg) = &deps.pg {
        b.set_party_service(Arc::new(PgPartyService::new(pg.reads().clone())));
    }
    #[cfg(not(feature = "postgres"))]
    let _ = deps;
}
