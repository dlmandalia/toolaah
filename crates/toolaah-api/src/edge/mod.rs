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
//!
//! CR-219: a body over `BODY_LIMIT` (declared by `Content-Length`, or streamed past the cap) still
//! gets 413 `PAYLOAD_TOO_LARGE` 1004 before any inner layer or handler runs, but the edge first
//! reads and drops up to [`DRAIN_LIMIT`] more bytes of it, inside the route deadline. A client that
//! sent the whole body then reads the 413 instead of a TCP reset from closing with unread bytes.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod deadline;
mod problem;
mod source;

use std::future::poll_fn;
use std::pin::Pin;
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::error_handling::HandleErrorLayer;
use axum::extract::Request;
use axum::http::header::CONTENT_LENGTH;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::{BoxError, Router};
use hyper::body::Body as _;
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

/// Most bytes of a rejected body the edge reads and drops before it answers 413 (CR-219).
pub const DRAIN_LIMIT: usize = BODY_LIMIT;
const _: () = assert!(DRAIN_LIMIT <= BODY_LIMIT);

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

/// Buffers the body up to `BODY_LIMIT`; a larger body gets 413 before any handler runs, once up
/// to `DRAIN_LIMIT` more of it is read and dropped.
async fn body_cap(req: Request, next: Next) -> Response {
    let declared = req
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    let (parts, mut body) = req.into_parts();
    if declared.is_some_and(|n| n > BODY_LIMIT) {
        drain(&mut body).await;
        return too_large();
    }
    let mut buf = Vec::new();
    loop {
        match next_data(&mut body).await {
            Ok(Some(data)) if buf.len() + data.len() > BODY_LIMIT => {
                drain(&mut body).await;
                return too_large();
            }
            Ok(Some(data)) => buf.extend_from_slice(&data),
            Ok(None) => break,
            Err(()) => return too_large(),
        }
    }
    next.run(Request::from_parts(parts, Body::from(buf))).await
}

/// Reads and drops the rest of a rejected body until it ends, fails or passes `DRAIN_LIMIT`
/// bytes, so the connection closes with no unread request bytes when the client sent the
/// whole body (a close with unread bytes is a TCP reset, which drops the 413 on Windows).
async fn drain(body: &mut Body) {
    let mut seen = 0;
    while seen <= DRAIN_LIMIT {
        match next_data(body).await {
            Ok(Some(data)) => seen += data.len(),
            Ok(None) | Err(()) => return,
        }
    }
}

/// The next data frame of `body`, `None` at its end; trailers are skipped.
async fn next_data(body: &mut Body) -> Result<Option<Bytes>, ()> {
    loop {
        let Some(frame) = poll_fn(|cx| Pin::new(&mut *body).poll_frame(cx)).await else {
            return Ok(None);
        };
        if let Ok(data) = frame.map_err(|_| ())?.into_data() {
            return Ok(Some(data));
        }
    }
}

fn too_large() -> Response {
    Problem::from(Error::new(
        ErrorCode::PayloadTooLarge,
        "request body is over 512 KB",
    ))
    .into_response()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::task::{Context, Poll};

    use axum::body::to_bytes;
    use axum::http::StatusCode;
    use axum::routing::any;
    use hyper::body::Frame;
    use tower::ServiceExt;

    use super::*;

    const CHUNK: usize = 64 * 1024;

    /// A request body of `len` bytes in `CHUNK` frames that counts the bytes the edge pulls.
    struct Counted {
        left: usize,
        pulled: Arc<AtomicUsize>,
    }

    impl hyper::body::Body for Counted {
        type Data = Bytes;
        type Error = std::convert::Infallible;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
            if self.left == 0 {
                return Poll::Ready(None);
            }
            let n = self.left.min(CHUNK);
            self.left -= n;
            self.pulled.fetch_add(n, Ordering::SeqCst);
            Poll::Ready(Some(Ok(Frame::data(Bytes::from(vec![b' '; n])))))
        }
    }

    /// `body_cap` around a handler that records it ran and echoes the body length.
    async fn send(len: usize, declared: bool) -> (Response, usize, bool) {
        let ran = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&ran);
        let app = Router::new()
            .route(
                "/x",
                any(move |body: Bytes| async move {
                    seen.store(true, Ordering::SeqCst);
                    body.len().to_string()
                }),
            )
            .layer(middleware::from_fn(body_cap));
        let pulled = Arc::new(AtomicUsize::new(0));
        let body = Body::new(Counted {
            left: len,
            pulled: Arc::clone(&pulled),
        });
        let mut req = Request::builder().method("POST").uri("/x");
        if declared {
            req = req.header(CONTENT_LENGTH, len);
        }
        let res = app.oneshot(req.body(body).unwrap()).await.unwrap();
        (
            res,
            pulled.load(Ordering::SeqCst),
            ran.load(Ordering::SeqCst),
        )
    }

    async fn assert_413(res: Response) {
        assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(res.headers()["content-type"], "application/problem+json");
        let body = to_bytes(res.into_body(), BODY_LIMIT).await.unwrap();
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["code_num"], 1004);
    }

    #[tokio::test]
    async fn body_cap_declared_oversized_is_413_after_draining_the_body() {
        let (res, pulled, ran) = send(BODY_LIMIT + 1, true).await;
        assert_413(res).await;
        assert!(!ran, "no handler runs for a declared-oversized body");
        assert_eq!(
            pulled,
            BODY_LIMIT + 1,
            "the rejected body is read to its end"
        );
    }

    #[tokio::test]
    async fn body_cap_streamed_oversized_is_413_after_draining_the_body() {
        let len = BODY_LIMIT + 4 * CHUNK;
        let (res, pulled, ran) = send(len, false).await;
        assert_413(res).await;
        assert!(!ran, "no handler runs for an oversized streamed body");
        assert_eq!(pulled, len, "the rejected body is read to its end");
    }

    #[tokio::test]
    async fn body_cap_drain_stops_at_drain_limit() {
        let (res, pulled, ran) = send(20 * BODY_LIMIT, true).await;
        assert_413(res).await;
        assert!(!ran);
        assert!(pulled <= DRAIN_LIMIT + CHUNK, "pulled {pulled}");
        let (res, pulled, _) = send(20 * BODY_LIMIT, false).await;
        assert_413(res).await;
        assert!(
            pulled <= BODY_LIMIT + DRAIN_LIMIT + 2 * CHUNK,
            "pulled {pulled}"
        );
    }

    #[tokio::test]
    async fn body_cap_under_cap_body_reaches_the_handler_intact() {
        for declared in [true, false] {
            let (res, pulled, ran) = send(BODY_LIMIT, declared).await;
            assert_eq!(res.status(), StatusCode::OK);
            assert!(ran);
            assert_eq!(pulled, BODY_LIMIT);
            let body = to_bytes(res.into_body(), BODY_LIMIT).await.unwrap();
            assert_eq!(body, BODY_LIMIT.to_string().as_bytes());
        }
    }
}
