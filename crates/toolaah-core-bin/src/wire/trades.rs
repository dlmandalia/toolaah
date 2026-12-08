//! ORDER: 10
//! Wires trades and parties. Seed created by U0.9; owned by U2.04; Postgres slots by U2.00z.
//!
//! Unit row (04-lld/02-w2-wiring §2): `TradeService` (M09), `PartyService` + `AliasMatcher` (M05),
//! `Pricing` (M07), `Tax` (M08). `AliasMatcher` is the M05 `ExactAliasMatcher` over an empty
//! snapshot (no I/O at wire time), `Pricing` is the M07 `PriceCalc` (CR-109) and `Tax` is the M08
//! `TaxCalc`. `PartyService` is the U2.00a `PgPartyService` on the `PgDb` reads pool (`PgDb`
//! exposes no writes pool, evidence/U2.00z/defects.md D1), set only when `Deps.pg` is present.
//! With `Deps.pg` this unit also sets the M03 `Idem` slot (CR-108): one `IdemService` over
//! `PgClaimStore` on `idempotency_key`, route `REST_ROUTE`, on the reads pool; and `TradeService`,
//! the `PgTradeService` over `PgTrade` with that `Idem`. Without `Deps.pg` both stay unset (mock in
//! test, exit 4 in prod); the in-memory claim store is never the prod `Idem`. `/trades*` still
//! answer 503 `3004` until the api's `trade_reader` and `trade_events` seams exist
//! (evidence/U2.00q/remaining.md).

use std::sync::Arc;

#[cfg(feature = "postgres")]
use toolaah_idem::idem::{IdemService, PgClaimStore, REST_ROUTE};
use toolaah_party::numbers_alias::ExactAliasMatcher;
#[cfg(feature = "postgres")]
use toolaah_party::pg::PgPartyService;
use toolaah_pricing::calc::PriceCalc;
use toolaah_tax::tax::TaxCalc;
#[cfg(feature = "postgres")]
use toolaah_trade::pg::{PgTrade, PgTradeService};

use crate::state::{Deps, StateBuilder};

/// Sets this unit's port slots from `deps`; no I/O (the pools are lazy).
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    b.set_alias_matcher(Arc::new(ExactAliasMatcher::default()));
    b.set_pricing(Arc::new(PriceCalc));
    b.set_tax(Arc::new(TaxCalc));
    #[cfg(feature = "postgres")]
    if let Some(pg) = &deps.pg {
        b.set_party_service(Arc::new(PgPartyService::new(pg.reads().clone())));
        let store = PgClaimStore::new(pg.reads().clone(), deps.clock.clone(), REST_ROUTE);
        let idem = Arc::new(IdemService::new(deps.clock.clone(), Arc::new(store)));
        b.set_idem(idem.clone());
        b.set_trade_service(Arc::new(PgTradeService::new(PgTrade::new(
            pg.reads().clone(),
            deps.ledger.clone(),
            idem,
            deps.clock.clone(),
        ))));
    }
    #[cfg(not(feature = "postgres"))]
    let _ = deps;
}
