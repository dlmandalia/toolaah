//! M25 edge (U1.64): `AppState`, problem+json mapping and the edge stack
//! `LoadShed -> ConcurrencyLimit(64) -> deadline(route class)` with a 512 KB body cap
//! (04-lld/00-contracts-api.md §1, 04-lld/01-budgets-edge.md row M25).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod deadline;
mod problem;

use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::error_handling::HandleErrorLayer;
use axum::extract::Request;
use axum::http::header::CONTENT_LENGTH;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::{BoxError, Router};
use toolaah_ports::{Clock, Db, Error, ErrorCode, Read, Settings};
use tower::ServiceBuilder;
use tower::limit::ConcurrencyLimitLayer;
use tower::load_shed::LoadShedLayer;

pub use deadline::{DeadlineLayer, READ_DEADLINE, SAVE_DEADLINE};
pub use problem::Problem;

/// In-flight request permits before the edge sheds (04-lld/00-contracts-api.md §1).
pub const MAX_IN_FLIGHT: usize = 64;

/// Request body cap; larger bodies get 413 `PAYLOAD_TOO_LARGE` (04-lld/00-contracts-api.md §1).
pub const BODY_LIMIT: usize = 512 * 1024;

/// Ports and clock every route handler uses (03-hld-modules §2 M25).
#[derive(Clone)]
pub struct AppState {
    /// M26 read views.
    pub read: Arc<dyn Read>,
    /// M04 versioned settings.
    pub settings: Arc<dyn Settings>,
    /// M01 database, for the quorum probe.
    pub db: Arc<dyn Db>,
    /// The only time source; deadlines sleep on it (03-hld-test §4).
    pub clock: Arc<dyn Clock>,
}

impl AppState {
    /// Builds the state from its ports.
    pub fn new(
        read: Arc<dyn Read>,
        settings: Arc<dyn Settings>,
        db: Arc<dyn Db>,
        clock: Arc<dyn Clock>,
    ) -> AppState {
        AppState {
            read,
            settings,
            db,
            clock,
        }
    }
}

/// Wraps `inner` in the edge layers, outermost first: shed when full, at most 64 in flight,
/// route-class deadline, body cap. One limiter instance serves every route of `inner`.
pub fn wrap(inner: Router, clock: Arc<dyn Clock>) -> Router {
    let service = ServiceBuilder::new()
        .layer(HandleErrorLayer::new(shed))
        .layer(LoadShedLayer::new())
        .layer(ConcurrencyLimitLayer::new(MAX_IN_FLIGHT))
        .layer(DeadlineLayer::new(clock))
        .layer(middleware::from_fn(body_cap))
        .service(inner);
    Router::new().fallback_service(service)
}

/// `LoadShed` fails only when every permit is taken: 503 `BUSY` at once, never queued.
async fn shed(_: BoxError) -> Response {
    Problem::from(Error::new(
        ErrorCode::Busy,
        "edge full: 64 requests in flight",
    ))
    .into_response()
}

/// Buffers the body up to `BODY_LIMIT`; a larger body gets 413 before any handler runs.
async fn body_cap(req: Request, next: Next) -> Response {
    let declared = req
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    if declared.is_some_and(|n| n > BODY_LIMIT) {
        return too_large();
    }
    let (parts, body) = req.into_parts();
    match to_bytes(body, BODY_LIMIT).await {
        Ok(bytes) => {
            next.run(Request::from_parts(parts, Body::from(bytes)))
                .await
        }
        Err(_) => too_large(),
    }
}

fn too_large() -> Response {
    Problem::from(Error::new(
        ErrorCode::PayloadTooLarge,
        "request body is over 512 KB",
    ))
    .into_response()
}
