//! ORDER: 40
//! Wires recon, asks, settings and vaults. Seed created by U0.9; owned by U2.07.
//!
//! Unit row (04-lld/02-w2-wiring §2): `Recon` (M19), `Asks` (M20), `Settings` (M04), `Sheet`
//! (M27). `Settings` is the M04 impl `Deps` already holds. `Recon`, `Asks` and `Sheet` stay unset
//! (mock in test, exit 4 in prod): their crates are not core-bin dependencies and export no port
//! impl yet (evidence/U2.07/defects.md).

use crate::state::{Deps, StateBuilder};

/// Sets this unit's port slots from `deps`; no I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    b.set_settings(deps.settings.clone());
}
