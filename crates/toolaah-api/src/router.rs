//! M25 router (U1.64, CR-045, CR-049): every resource router under `/v1` inside the edge stack,
//! and `/v1/healthz`, `/v1/readyz` outside the concurrency limit
//! (04-lld/00-contracts-api.md §1, §4). Root `/healthz` and `/readyz` are aliases over the same
//! handlers, also outside the concurrency limit, for container healthchecks and the live e2e
//! stack (CR-148, D-628).
//!
//! Mounted in order: `read`, `settings`, `trades`, `parties`, `stock`, `alloc`, `delivery`, `do`,
//! `docs`, `wa`, `asks`. A router is live when every `AppState` slot its state needs is set:
//! `trades` needs `trade_service`, `trade_reader` and `trade_events` (one `TradesState`, so one
//! 32-stream SSE cap, per call); `parties`, `stock`, `alloc`, `delivery`, `do` and `docs` need
//! their service or store; `wa` needs `wa_flow`, `wa_outbox` and `bridge_auth`; `asks` needs
//! `asks` and `bridge_auth`. Otherwise each of its paths answers `edge::unset_slot` (503 `BUSY`)
//! and no port is called. `/wa/*` and `/asks/*` answer `edge::no_bridge_auth` (401) when
//! `bridge_auth` is unset, before any 503; with it set, an unwired `/wa/*` route checks the bearer
//! first, then answers 503.
//!
//! Every other path falls back by prefix (CR-207): `/v1` and `/v1/*` go to the edge stack as
//! above, so an unknown `/v1` path stays 404; any other path goes to `routes::ui`, which serves
//! the built UI from [`ui::DEFAULT_UI_DIR`] (or the directory given to [`router_with_ui`]),
//! outside the edge stack. When that directory is missing or not a directory, every other path
//! goes to the edge stack too (404).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::convert::Infallible;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};

use crate::edge::{self, AppState};
use crate::routes::asks::{self, AsksState};
use crate::routes::trades::{self, TradesState};
use crate::routes::ui::{self, UiDir};
use crate::routes::wa::{self, BridgeAuth, WaState};
use crate::routes::{alloc, delivery, r#do, docs, parties, read, settings, stock};

/// Paths each generic router serves, relative to `/v1`; they answer 503 while it is unwired.
const TRADES: &[&str] = &[
    "/trades",
    "/trades/{id}",
    "/trades/{id}/events",
    "/trades/{id}/fix",
    "/trades/{id}/cancel",
    "/trades/{id}/side-fix",
    "/trades/{id}/premium",
];
const PARTIES: &[&str] = &[
    "/parties",
    "/parties/{id}",
    "/parties/{id}/aliases",
    "/parties/{id}/numbers",
    "/parties/{id}/gst-cos",
];
const STOCK: &[&str] = &["/receipts", "/bars/{id}", "/bars/{id}/same-distinct"];
const ALLOC: &[&str] = &[
    "/allotments/run",
    "/allotments/manual",
    "/allotments/impact",
];
const DELIVERY: &[&str] = &["/deliveries"];
const DO: &[&str] = &["/dos", "/dos/{id}/approve"];
const DOCS: &[&str] = &["/docs/{id}/v/{n}/file"];
const WA: &[&str] = &["/wa/inbound", "/wa/outbox", "/wa/outbox/{id}/ack"];
const ASKS: &[&str] = &["/asks/{id}/answer"];

/// The whole API with the UI served from [`ui::DEFAULT_UI_DIR`].
pub fn router(state: AppState) -> Router {
    router_with_ui(state, Path::new(ui::DEFAULT_UI_DIR))
}

/// The whole API: health first, `/v1` through `edge::wrap`, other paths from `ui_dir` when it
/// is a directory, else through `edge::wrap` too.
pub fn router_with_ui(state: AppState, ui_dir: &Path) -> Router {
    let trades_state = match (
        &state.trade_service,
        &state.trade_reader,
        &state.trade_events,
    ) {
        (Some(service), Some(reader), Some(events)) => Some(TradesState::new(
            Arc::clone(service),
            Arc::clone(reader),
            Arc::clone(events),
        )),
        _ => None,
    };
    let resources = Router::new()
        .merge(read::routes())
        .merge(settings::routes())
        .with_state(state.clone())
        .merge(mount(trades_state, trades::router::<TradesState>, TRADES))
        .merge(mount(state.party_service.clone(), parties::router, PARTIES))
        .merge(mount(state.stock_service.clone(), stock::router, STOCK))
        .merge(mount(state.alloc_service.clone(), alloc::router, ALLOC))
        .merge(mount(
            state.delivery_service.clone(),
            delivery::router,
            DELIVERY,
        ))
        .merge(mount(state.do_service.clone(), r#do::router, DO))
        .merge(mount(state.doc_store.clone(), docs::router, DOCS))
        .merge(wa_routes(&state))
        .merge(asks_routes(&state));
    let edged = edge::wrap(
        Router::new().nest("/v1", resources),
        Arc::clone(&state.clock),
    );
    let health = Router::new()
        .route("/v1/healthz", get(read::healthz))
        .route("/v1/readyz", get(read::readyz))
        .route("/healthz", get(read::healthz))
        .route("/readyz", get(read::readyz))
        .with_state(state);
    match UiDir::open(ui_dir) {
        Some(ui) => health.fallback_service(tower::service_fn(move |req: Request| {
            by_prefix(edged.clone(), ui.clone(), req)
        })),
        None => health.fallback_service(edged),
    }
}

/// `/v1` and `/v1/*` to the edge stack, every other path to the UI.
async fn by_prefix(edged: Router, ui: UiDir, req: Request) -> Result<Response, Infallible> {
    let path = req.uri().path();
    if path == "/v1" || path.starts_with("/v1/") {
        tower::ServiceExt::oneshot(edged, req).await
    } else {
        Ok(ui.serve(req).await)
    }
}

/// `live` over its state when the state could be built, else `paths` answering 503.
fn mount<T>(state: Option<T>, live: fn() -> Router<T>, paths: &[&str]) -> Router
where
    T: Clone + Send + Sync + 'static,
{
    match state {
        Some(st) => live().with_state(st),
        None => unwired(paths),
    }
}

/// Every method on `paths` answers `edge::unset_slot`.
fn unwired(paths: &[&str]) -> Router {
    paths.iter().fold(Router::new(), |r, path| {
        r.route(path, any(|| async { edge::unset_slot() }))
    })
}

/// Every method on `paths` answers `edge::no_bridge_auth`.
fn no_bridge_auth(paths: &[&str]) -> Router {
    paths.iter().fold(Router::new(), |r, path| {
        r.route(path, any(|| async { edge::no_bridge_auth() }))
    })
}

/// `/wa/*`: 401 without `bridge_auth`; live with every slot; else bearer check, then 503.
fn wa_routes(state: &AppState) -> Router {
    let Some(auth) = state.bridge_auth.clone() else {
        return no_bridge_auth(WA);
    };
    match (&state.wa_flow, &state.wa_outbox) {
        (Some(flow), Some(outbox)) => wa::router::<WaState>().with_state(WaState::new(
            Arc::clone(flow),
            Arc::clone(outbox),
            auth,
        )),
        _ => WA
            .iter()
            .fold(Router::new(), |r, path| {
                r.route(path, any(bearer_then_unset))
            })
            .with_state(auth),
    }
}

/// An unwired `/wa/*` route: the bridge bearer first, then the unset-slot 503.
async fn bearer_then_unset(
    State(auth): State<Arc<dyn BridgeAuth>>,
    headers: HeaderMap,
) -> Response {
    match wa::require_bearer(&headers, auth.as_ref()) {
        Ok(()) => edge::unset_slot(),
        Err(reject) => reject.into_response(),
    }
}

/// `/asks/*`: 401 without `bridge_auth`, else live with `asks` or 503 without it.
fn asks_routes(state: &AppState) -> Router {
    let Some(auth) = state.bridge_auth.clone() else {
        return no_bridge_auth(ASKS);
    };
    let asks_state = state
        .asks
        .as_ref()
        .map(|a| AsksState::new(Arc::clone(a), auth));
    mount(asks_state, asks::router::<AsksState>, ASKS)
}
