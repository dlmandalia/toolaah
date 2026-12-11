//! ORDER: 60
//! Wires read views and SSE. Seed created by U0.9; owned by U2.09.
//!
//! Unit row (04-lld/02-w2-wiring §2): `Read` (M26) and `Metrics` (M35). Both stay unset (mock in
//! test, exit 4 in prod): `toolaah-read` and `toolaah-metrics` are not core-bin dependencies, and
//! their impls (`ReadViews`, `StatusReader`, `MetricsRecorder`) need Db-backed stores that do not
//! exist yet (evidence/U2.09/defects.md). The SSE hub and ack gate are U2.02's `AppState` slots.

use crate::state::{Deps, StateBuilder};

/// Sets this unit's port slots; no I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    // Unset (no impl core-bin can name): Read, Metrics.
    let _ = (b, deps);
}
