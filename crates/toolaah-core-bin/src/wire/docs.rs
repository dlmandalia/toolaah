//! ORDER: 30
//! Wires docs, do and delivery. Seed created by U0.9; owned by U2.06; Postgres slots by U2.00z, U2.00q.
//!
//! Unit row (04-lld/02-w2-wiring §2): `DoService` (M16), `DocStore` + `Series` (M14), `Render`
//! (M15), `VaultDelivery` + `TemplateStore` (M17), `DeliveryService` (M18). `Render` is
//! `TypstRenderer` and `TemplateStore` is `TemplateRepo`. With `Deps.pg` present: `DocStore` is
//! `DocStoreImpl` over the U2.00g `PgStorage`; `Series` is the U2.00g `PgSeries` (caller's `Tx`, no
//! pool); `DoService` is the U2.00f `PgDoService` with `Asks` = `OpenAnswer<PgAskStore>` (CR-068)
//! on the ASK series of the Settings `default_issuer`, read from the snapshot at wire time (no I/O;
//! without a valid key `DoService` stays unset); `DeliveryService` is the U2.00i `PgDelivery` over
//! the CR-069 `PgExtraShortStore` and `PgCarrySettleAskHook` (the hook reads `fr60_delivery_jid` and
//! `default_issuer` from `Settings` on each call). The pools are the `PgDb` reads pool (`PgDb`
//! exposes no writes pool, evidence/U2.00z/defects.md D1). `PgExtraShortStore` takes the same empty
//! M06 `CommodityUnits` snapshot as `AllocService` (main has no `Units` loader), so every
//! `extra_short` call fails closed with NOT_FOUND until one lands (evidence/U2.00q/defects.md).
//! Still unset (mock in test, exit 4 in prod; evidence/U2.00q/remaining.md): `VaultDelivery`, whose
//! CR-071 email sender needs a real `MailTransport` that main does not have (evidence/CR-071/
//! defects.md D1, owner CR-071 follow-up #616).

use std::collections::HashMap;
use std::sync::Arc;

#[cfg(feature = "postgres")]
use toolaah_asks::open_answer::OpenAnswer;
#[cfg(feature = "postgres")]
use toolaah_asks::pg::PgAskStore;
#[cfg(feature = "postgres")]
use toolaah_commodity::units::CommodityUnits;
#[cfg(feature = "postgres")]
use toolaah_delivery::pg::{
    DEFAULT_ISSUER_KEY, PgCarrySettleAskHook, PgDelivery, PgExtraShortStore,
};
#[cfg(feature = "postgres")]
use toolaah_do::pg::PgDoService;
#[cfg(feature = "postgres")]
use toolaah_docs::docstore::DocStoreImpl;
#[cfg(feature = "postgres")]
use toolaah_docs::pg::{PgSeries, PgStorage};
#[cfg(feature = "postgres")]
use toolaah_ports::Settings;
use toolaah_render::world::TypstRenderer;
#[cfg(feature = "postgres")]
use toolaah_types::IssuerId;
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
        match default_issuer(deps.settings.as_ref()) {
            Some(issuer) => {
                let asks = OpenAnswer::new(PgAskStore::new(pg.reads().clone(), issuer));
                b.set_do_service(Arc::new(PgDoService::new(
                    pg.reads().clone(),
                    deps.db.clone(),
                    deps.ledger.clone(),
                    Arc::new(asks),
                    deps.clock.clone(),
                    deps.settings.clone(),
                )));
            }
            None => eprintln!("toolaah-core-bin: DoService unset: no valid default_issuer setting"),
        }
        match CommodityUnits::new(Vec::new(), Vec::new(), Vec::new()) {
            Ok(units) => {
                b.set_delivery_service(Arc::new(PgDelivery::new(
                    deps.db.clone(),
                    deps.ledger.clone(),
                    deps.clock.clone(),
                    PgExtraShortStore::new(Arc::new(units)),
                    Arc::new(PgCarrySettleAskHook::new(deps.settings.clone())),
                )));
            }
            Err(e) => eprintln!("toolaah-core-bin: DeliveryService unset: units snapshot: {e}"),
        }
    }
    #[cfg(not(feature = "postgres"))]
    let _ = deps;
}

/// The Settings `default_issuer` as `toolaah-do` and `toolaah-delivery` read it: a JSON integer or
/// a JSON string of digits, above 0. `None` when missing or not an issuer id.
#[cfg(feature = "postgres")]
fn default_issuer(settings: &dyn Settings) -> Option<IssuerId> {
    let text = settings.get(DEFAULT_ISSUER_KEY).ok()?.value;
    let text = text.trim();
    let raw = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(text);
    raw.parse::<i64>()
        .ok()
        .filter(|i| *i > 0)
        .map(IssuerId::new)
}
