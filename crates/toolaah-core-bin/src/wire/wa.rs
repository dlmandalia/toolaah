//! ORDER: 50
//! Wires wa: `/v1/wa/inbound`, `/v1/wa/outbox` and `/v1/wa/outbox/{id}/ack` (U2.08).
//!
//! Unit row (04-lld/02-w2-wiring §2): `WaFlow` (M24), `Idem` (M03), `WaParse` (M23), `Outbox`
//! (M21), `Notify` (M22) and `AiClient`: the `AiAdapter` port as an HTTP client to the adapter's
//! `POST {ai_adapter.url}/v1/extract`, with one keep-alive pool, a per-call timeout of
//! `cloud_window_ms` or `local_deadline_ms` + 200 ms (3003), `exhausted` mapped to 3002 (ask) and
//! busy to 3004 with no retry. `Outbox` is the M21 impl `Deps` already holds. `WaFlow`, `Idem`,
//! `WaParse` and `Notify` stay unset (mock in test, exit 4 in prod): no impl buildable from `Deps`
//! is a core-bin dependency. `AiClient` is not built: core-bin has no HTTP client dependency and
//! `Deps` carries no `ai_adapter.url` (evidence/U2.08/defects.md).

use crate::state::{Deps, StateBuilder};

/// Sets this unit's port slots from `deps`; no I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    // Unset (evidence/U2.08/defects.md): WaFlow, Idem, WaParse, Notify, AiAdapter.
    b.set_outbox(deps.outbox.clone());
}
