//! ORDER: 30
//! Wires docs, do and delivery. Seed created by U0.9; owned by U2.06; Postgres slots by U2.00z.
//!
//! Unit row (04-lld/02-w2-wiring §2): `DoService` (M16), `DocStore` + `Series` (M14), `Render`
//! (M15), `VaultDelivery` + `TemplateStore` (M17), `DeliveryService` (M18). `Render` is
//! `TypstRenderer` and `TemplateStore` is `TemplateRepo`. `DocStore` is `DocStoreImpl` over the
//! U2.00g `PgStorage` on the `PgDb` reads pool (`PgDb` exposes no writes pool, evidence/U2.00z/
//! defects.md D1) and `Series` is the U2.00g `PgSeries` (caller's `Tx`, no pool); both are set only
//! when `Deps.pg` is present. Still unset (mock in test, exit 4 in prod; evidence/U2.00z/
//! remaining.md): `DoService`, `VaultDelivery` and `DeliveryService`. Their impls landed in CR-068
//! (`PgAskStore`), CR-071 (`VaultSender`) and CR-069 (`PgExtraShortStore`,
//! `PgCarrySettleAskHook`); their core-bin wiring is U2.00q #617.

use std::collections::HashMap;
use std::sync::Arc;

#[cfg(feature = "postgres")]
use toolaah_docs::docstore::DocStoreImpl;
#[cfg(feature = "postgres")]
use toolaah_docs::pg::{PgSeries, PgStorage};
use toolaah_render::world::TypstRenderer;
use toolaah_vault::templates::TemplateRepo;

use crate::state::{Deps, StateBuilder};

/// Sets this unit's port slots; no I/O (the pools are lazy).
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    // Fonts and template assets are not in Deps yet, so the renderer starts with none.
    b.set_render(Arc::new(TypstRenderer::new(Vec::new(), HashMap::new())));
    b.set_template_store(Arc::new(TemplateRepo::new()));
    #[cfg(feature = "postgres")]
    if let Some(pg) = &deps.pg {
        let storage = Arc::new(PgStorage::new(pg.reads().clone()));
        b.set_doc_store(Arc::new(DocStoreImpl::new(storage, deps.clock.clone())));
        b.set_series(Arc::new(PgSeries::new()));
    }
    #[cfg(not(feature = "postgres"))]
    let _ = deps;
}
