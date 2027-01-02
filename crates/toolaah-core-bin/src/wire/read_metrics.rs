//! ORDER: 62
//! Wires the `Read` (M26) and `Metrics` (M35) port slots over Postgres (CR-142, D-622).
//!
//! - **Read.** CR-133 `ReadViews<PgReadStore, StatusProvider<PgStatusStore, PgEventStore>>`, every
//!   store on the `PgDb` read pool. The api router merges `read::routes()` over this slot, so it
//!   mounts `/v1/dashboard`, `/v1/status` and `/v1/pending`. `/v1/events` is served from the `event`
//!   ledger by `PgEventStore` (CR-153). `PgStatusStore` takes the `Deps` clock for the CR-224
//!   desk's business day (ADR-019).
//! - **Metrics.** CR-132 `pg_metrics` (`MetricsRecorder<PgMetricsStore>`) on the `PgDb` write
//!   pool: it only inserts sql/0013 rows.
//!
//! No `Deps` Postgres handle (or no `postgres` feature) leaves both slots unset. Runs after
//! `wire/read.rs` (ORDER 60), which sets nothing. No I/O at wire time: the pools are lazy.

#[cfg(feature = "postgres")]
use std::sync::Arc;

#[cfg(feature = "postgres")]
use toolaah_metrics::pg::pg_metrics;
#[cfg(feature = "postgres")]
use toolaah_read::pg::{PgEventStore, PgReadStore, PgStatusStore};
#[cfg(feature = "postgres")]
use toolaah_read::status_sse::StatusProvider;
#[cfg(feature = "postgres")]
use toolaah_read::views::ReadViews;

use crate::state::{Deps, StateBuilder};

/// Sets `Read` and `Metrics` from the `Deps` Postgres handle; unset without it. No I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    #[cfg(feature = "postgres")]
    if let Some(pg) = &deps.pg {
        b.set_read(Arc::new(ReadViews::new(
            PgReadStore::new(pg.reads().clone()),
            StatusProvider::new(
                PgStatusStore::new(pg.reads().clone(), Arc::clone(&deps.clock)),
                PgEventStore::new(pg.reads().clone()),
            ),
        )));
        b.set_metrics(Arc::new(pg_metrics(pg.writes().clone())));
    }
    #[cfg(not(feature = "postgres"))]
    let _ = (b, deps);
}
