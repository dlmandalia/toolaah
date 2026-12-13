//! M25 edge (U1.64): `AppState`, problem+json mapping and the edge stack
//! `LoadShed -> ConcurrencyLimit(64) -> deadline(route class)` with a 512 KB body cap
//! (04-lld/00-contracts-api.md §1, 04-lld/01-budgets-edge.md row M25). CR-140: the route classes
//! are `read` 5 s, `save` 1.5 s, `wa_in` 1 s, `poll` 30 s and `sse` none (04-lld/02-w2-wiring.md
//! §1), picked by method and full `/v1/...` path (see [`DeadlineLayer`]).
//!
//! CR-045: `AppState` keeps `read`, `settings`, `db` and `clock` required and adds one optional
//! slot per port the resource routers call, named as core-bin's `Ports`, plus the api-local seams
//! `trade_reader`, `trade_events`, `wa_outbox` and `bridge_auth`. `AppState::new` leaves every slot
//! `None`; `with_<slot>` sets one. A router whose slots are not all set answers every route with
//! `unset_slot` (503 `BUSY` 3004 with `retry_after_ms`); with `bridge_auth` unset, `/wa/*` and
//! `/asks/*` answer `no_bridge_auth` (401 `UNAUTHORIZED` 1005) first (see `router`).
//!
//! CR-093 (ADR-029 S-02): `wrap` ends with a source-trust layer inside the body cap. A request with
//! an `X-Source: wa` header needs `Authorization: Bearer <token>` that the injected [`SourceAuth`]
//! accepts, else 401 `UNAUTHORIZED` 1005 before any route or port runs. The app injects the verifier
//! with [`with_source_auth`] as a request extension; without one every `wa` request fails closed
//! with 401. Other `X-Source` values pass untouched, and `/wa/*` and `/asks/*` keep their own bearer
//! check. The same layer answers [`forbidden`] (403) to any non-`GET`/`HEAD` on
//! `/v1/settings/outbound_gate` or `/v1/settings/lks_jid_allowlist` (percent-decoded), so only the
//! gated outbound routes write those keys.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod deadline;
mod problem;
mod source;

use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::error_handling::HandleErrorLayer;
use axum::extract::Request;
use axum::http::header::CONTENT_LENGTH;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::{BoxError, Router};
use toolaah_ports::{
    AliasMatcher, AllocEngine, AllocService, Asks, Clock, Db, DeliveryService, DoService, DocStore,
    Error, ErrorCode, ExcessLedger, PartyService, Pricing, Read, Recon, Render, Series, Settings,
    Sheet, StockService, Tax, TemplateStore, TradeService, VaultDelivery, WaFlow,
};
use tower::ServiceBuilder;
use tower::limit::ConcurrencyLimitLayer;
use tower::load_shed::LoadShedLayer;

pub use deadline::{DeadlineLayer, POLL_DEADLINE, READ_DEADLINE, SAVE_DEADLINE, WA_IN_DEADLINE};
pub use problem::Problem;
pub use source::{SourceAuth, forbidden, with_source_auth};

use crate::routes::trades::{TradeEvents, TradeReader};
use crate::routes::wa::{BridgeAuth, WaOutboxSource};

/// In-flight request permits before the edge sheds (04-lld/00-contracts-api.md §1).
pub const MAX_IN_FLIGHT: usize = 64;

/// Request body cap; larger bodies get 413 `PAYLOAD_TOO_LARGE` (04-lld/00-contracts-api.md §1).
pub const BODY_LIMIT: usize = 512 * 1024;

/// `AppState` with its required ports and one `Option` slot plus `with_*` setter per entry.
macro_rules! app_state {
    ($($field:ident, $setter:ident: $Trait:ident;)*) => {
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
            $(
                #[doc = concat!("`", stringify!($Trait), "` slot; `None` until `", stringify!($setter), "`.")]
                pub $field: Option<Arc<dyn $Trait>>,
            )*
        }

        impl AppState {
            /// Builds the state from its required ports; every slot starts unset.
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
                    $($field: None,)*
                }
            }

            $(
                #[doc = concat!("Sets the `", stringify!($Trait), "` slot.")]
                pub fn $setter(mut self, port: Arc<dyn $Trait>) -> AppState {
                    self.$field = Some(port);
                    self
                }
            )*
        }
    };
}

app_state! {
    trade_service, with_trade_service: TradeService;
    party_service, with_party_service: PartyService;
    alias_matcher, with_alias_matcher: AliasMatcher;
    pricing, with_pricing: Pricing;
    tax, with_tax: Tax;
    stock_service, with_stock_service: StockService;
    alloc_service, with_alloc_service: AllocService;
    alloc_engine, with_alloc_engine: AllocEngine;
    excess_ledger, with_excess_ledger: ExcessLedger;
    do_service, with_do_service: DoService;
    doc_store, with_doc_store: DocStore;
    series, with_series: Series;
    render, with_render: Render;
    vault_delivery, with_vault_delivery: VaultDelivery;
    template_store, with_template_store: TemplateStore;
    delivery_service, with_delivery_service: DeliveryService;
    recon, with_recon: Recon;
    asks, with_asks: Asks;
    sheet, with_sheet: Sheet;
    wa_flow, with_wa_flow: WaFlow;
    trade_reader, with_trade_reader: TradeReader;
    trade_events, with_trade_events: TradeEvents;
    wa_outbox, with_wa_outbox: WaOutboxSource;
    bridge_auth, with_bridge_auth: BridgeAuth;
}

/// Wraps `inner` in the edge layers, outermost first: shed when full, at most 64 in flight,
/// route-class deadline, body cap, source trust. One limiter instance serves every route of
/// `inner`.
pub fn wrap(inner: Router, clock: Arc<dyn Clock>) -> Router {
    let service = ServiceBuilder::new()
        .layer(HandleErrorLayer::new(shed))
        .layer(LoadShedLayer::new())
        .layer(ConcurrencyLimitLayer::new(MAX_IN_FLIGHT))
        .layer(DeadlineLayer::new(clock))
        .layer(middleware::from_fn(body_cap))
        .layer(middleware::from_fn(source::source_trust))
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

/// The one answer for a route whose router has an unset slot: 503 `BUSY` with `retry_after_ms`.
pub fn unset_slot() -> Response {
    Problem::from(Error::new(ErrorCode::Busy, "port not wired for this route")).into_response()
}

/// `/wa/*` and `/asks/*` with no `BridgeAuth` slot: 401 `UNAUTHORIZED` for every request.
pub fn no_bridge_auth() -> Response {
    Problem::from(Error::new(
        ErrorCode::Unauthorized,
        "bridge bearer check not wired",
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
