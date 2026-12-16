//! ORDER: 70
//! Serves `GET /v1/vaults` (paths/vaults.yaml `listVaults`; CR-164, D-644): every `vault` row
//! (sql/0004), active and inactive, as `{id, version, name, active}`, sorted by id.
//!
//! The handler reads `AppState.pg` (the same `PgDb` as `Deps.pg`) through
//! `toolaah_vault::pg::PgVaultStore::list` on the reads pool and sorts the rows, since that list
//! is unordered. No `PgDb` (or no `postgres` feature) answers `edge::unset_slot()` (503 / 3004);
//! a store error is problem+json through `toolaah-api`'s `Problem`. It sets no slot, so there is
//! no `wire` fn. `app::router` mounts [`router`] at [`PATHS`] inside its own `edge::wrap`.

use axum::Router;
use axum::extract::State;
use axum::response::Response;
use axum::routing::get;
#[cfg(feature = "postgres")]
use axum::{Json, response::IntoResponse};
#[cfg(feature = "postgres")]
use serde_json::{Value, json};
#[cfg(feature = "postgres")]
use toolaah_api::edge::Problem;
#[cfg(feature = "postgres")]
use toolaah_vault::pg::PgVaultStore;

use crate::state::AppState;

/// Vaults list path.
pub const VAULTS: &str = "/v1/vaults";
/// The paths `app.rs` mounts [`router`] at, one `route_service` each.
pub const PATHS: [&str; 1] = [VAULTS];

/// A router with exactly `GET` [`VAULTS`] over `AppState`.
pub fn router() -> Router<AppState> {
    Router::new().route(VAULTS, get(list))
}

/// 200 with the vaults sorted by id; 503 / 3004 without a `PgDb`.
#[cfg(feature = "postgres")]
async fn list(State(s): State<AppState>) -> Response {
    let Some(pg) = &s.pg else {
        return toolaah_api::edge::unset_slot();
    };
    let mut vaults = match PgVaultStore::new(pg.reads().clone()).list().await {
        Ok(v) => v,
        Err(err) => return Problem::from(err).into_response(),
    };
    vaults.sort_by_key(|v| v.id.get());
    let rows = vaults
        .iter()
        .map(|v| {
            json!({
                "id": v.id.get(),
                "version": i64::from(v.version.get()),
                "name": v.name,
                "active": v.active,
            })
        })
        .collect();
    Json(Value::Array(rows)).into_response()
}

/// Without the `postgres` feature there is no store: always 503 / 3004.
#[cfg(not(feature = "postgres"))]
async fn list(State(_): State<AppState>) -> Response {
    toolaah_api::edge::unset_slot()
}
