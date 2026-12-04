//! ORDER: 30
//! Wires docs, do and delivery. Seed created by U0.9; owned by U2.06.
//!
//! Unit row (04-lld/02-w2-wiring §2): `DoService` (M16), `DocStore` + `Series` (M14), `Render`
//! (M15), `VaultDelivery` + `TemplateStore` (M17), `DeliveryService` (M18). Only `Render`
//! (`TypstRenderer`) and `TemplateStore` (`TemplateRepo`) have a merged impl buildable from `Deps`;
//! the rest stay unset (mock in test, exit 4 in prod) per evidence/U2.06/defects.md.

use std::collections::HashMap;
use std::sync::Arc;

use toolaah_render::world::TypstRenderer;
use toolaah_vault::templates::TemplateRepo;

use crate::state::{Deps, StateBuilder};

/// Sets this unit's port slots; no I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    let _ = deps;
    // Unset (no merged impl over Deps): DoService, DocStore, Series, VaultDelivery, DeliveryService.
    // Fonts and template assets are not in Deps yet, so the renderer starts with none.
    b.set_render(Arc::new(TypstRenderer::new(Vec::new(), HashMap::new())));
    b.set_template_store(Arc::new(TemplateRepo::new()));
}
