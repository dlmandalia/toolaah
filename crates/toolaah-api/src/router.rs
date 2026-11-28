//! M25 router (U1.64): the read and settings routes under `/v1` inside the edge stack, and
//! `/v1/healthz`, `/v1/readyz` outside the concurrency limit (04-lld/00-contracts-api.md §1, §4).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use axum::Router;
use axum::routing::get;

use crate::edge::{self, AppState};
use crate::routes::{read, settings};

/// The whole API: health first, every other path through `edge::wrap`.
pub fn router(state: AppState) -> Router {
    let resources = Router::new()
        .merge(read::routes())
        .merge(settings::routes())
        .with_state(state.clone());
    let edged = edge::wrap(
        Router::new().nest("/v1", resources),
        Arc::clone(&state.clock),
    );
    Router::new()
        .route("/v1/healthz", get(read::healthz))
        .route("/v1/readyz", get(read::readyz))
        .with_state(state)
        .fallback_service(edged)
}
