//! M25 trades routes and the re-allot SSE stream (U1.59; FR-10, FR-30, NFR-2;
//! contracts/openapi/paths/trades.yaml; 04-lld/00-contracts-api §1, §4; 04-lld/00-error-codes §1, §3).
//!
//! The six writes call `TradeService`; the read and the stream use the `TradeReader` and
//! `TradeEvents` seams below. A route makes at most one port call and none after an error.
//!
//! CR-121 (D-604; FR-125): `getTrade` calls `TradeReader::get_view` once. A reader that returns
//! `stock: Some` adds `peti_count` (only when `Some`) and `allotted_bars` (`[]` when empty) to the
//! body; the default `get_view` wraps `get` with `stock: None`, so neither field is sent. The six
//! writes never send either field.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
#![allow(clippy::result_large_err)]

use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{FromRef, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use hyper::body::{Body, Bytes, Frame};
use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::Value;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::time::{Interval, MissedTickBehavior};
use toolaah_ports::{
    Error, ErrorCode, FieldErr, IstDate, PricingType, ReallotState, Side, Source, Trade,
    TradeCreate, TradePatch, TradeService, UnitQty, WriteCtx,
};
use toolaah_types::{BarId, CommodityId, Money, PartyId, Qty, TradeId, Version};

use crate::r#gen::error_code::ErrorCode as WireCode;
use crate::r#gen::openapi as wire;

/// Heartbeat interval: `: ping` after this long without output (paths/trades.yaml streamTradeEvents).
pub const SSE_PING: Duration = Duration::from_secs(15);

/// Open SSE streams per `TradesState` (paths/trades.yaml streamTradeEvents: cap 32).
const SSE_MAX_STREAMS: usize = 32;

/// First SSE frame: client reconnect delay (04-lld/00-contracts-api §1).
const RETRY_FRAME: &[u8] = b"retry: 2000\n\n";

/// SSE heartbeat comment (04-lld/00-contracts-api §1).
const PING_FRAME: &[u8] = b": ping\n\n";

/// `retry_after_ms` on 3001 QUORUM_LOST and 3004 BUSY (04-lld/00-error-codes §1).
const RETRY_AFTER_MS: i64 = 1000;

/// Per-process problem `trace_id` counter (04-lld/00-error-codes §1).
static TRACE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Read seam for `GET /trades/{id}`; `TradeService` has no read method (paths/trades.yaml getTrade).
pub trait TradeReader: Send + Sync {
    /// The trade with its current `version` and `reallot_state`, or `NOT_FOUND`.
    fn get(&self, id: TradeId) -> Pin<Box<dyn Future<Output = Result<Trade, Error>> + Send + '_>>;

    /// The trade and, when this reader has them, its peti count and allotted bars (CR-121). The
    /// default is [`TradeReader::get`] with `stock: None`.
    fn get_view(
        &self,
        id: TradeId,
    ) -> Pin<Box<dyn Future<Output = Result<TradeView, Error>> + Send + '_>> {
        let trade = self.get(id);
        Box::pin(async move { trade.await.map(|trade| TradeView { trade, stock: None }) })
    }
}

/// A trade with its stock fields, as `getTrade` sends it (core-v1.yaml `Trade`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeView {
    /// The trade.
    pub trade: Trade,
    /// `peti_count` and `allotted_bars`; `None` sends neither field.
    pub stock: Option<TradeStock>,
}

/// FR-125 peti count and live allotted bars of a trade (core-v1.yaml `Trade`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeStock {
    /// `peti_count`; `None` (gold) sends no key.
    pub peti_count: Option<u32>,
    /// `allotted_bars`: bars with a live (not REVERSED) allocation to the trade.
    pub allotted_bars: Vec<AllottedBar>,
}

/// One `allotted_bars` item (core-v1.yaml `Trade.allotted_bars`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllottedBar {
    /// `bar_id`.
    pub bar_id: BarId,
    /// `bar_no`; `None` sends no key.
    pub bar_no: Option<String>,
    /// `weight` in the commodity's base unit.
    pub weight: UnitQty,
}

/// One re-allot event for a trade (paths/trades.yaml streamTradeEvents; core-v1.yaml `ReallotEvent`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeEvent {
    /// Alloc-commit event seq, the second half of the SSE `id`.
    pub seq: i64,
    /// Trade the event is for.
    pub trade_id: TradeId,
    /// Re-allot state after the commit.
    pub reallot_state: ReallotState,
    /// Trade version after the commit.
    pub version: Version,
}

impl TradeEvent {
    /// Builds an event (paths/trades.yaml streamTradeEvents).
    pub fn new(
        seq: i64,
        trade_id: TradeId,
        reallot_state: ReallotState,
        version: Version,
    ) -> TradeEvent {
        TradeEvent {
            seq,
            trade_id,
            reallot_state,
            version,
        }
    }
}

/// Event seam for `GET /trades/{id}/events` (paths/trades.yaml streamTradeEvents).
pub trait TradeEvents: Send + Sync {
    /// Events with `seq > after_seq` first, then live ones; `NOT_FOUND` for an unknown trade.
    fn subscribe(
        &self,
        id: TradeId,
        after_seq: Option<i64>,
    ) -> Result<mpsc::Receiver<TradeEvent>, Error>;
}

/// State the trades router needs; mount it with `FromRef` from the app state.
#[derive(Clone)]
pub struct TradesState {
    /// M09 trade writes.
    pub service: Arc<dyn TradeService>,
    /// Trade reads.
    pub reader: Arc<dyn TradeReader>,
    /// Re-allot events.
    pub events: Arc<dyn TradeEvents>,
    streams: Arc<Semaphore>,
}

impl TradesState {
    /// State with a fresh 32-stream SSE cap.
    pub fn new(
        service: Arc<dyn TradeService>,
        reader: Arc<dyn TradeReader>,
        events: Arc<dyn TradeEvents>,
    ) -> TradesState {
        TradesState {
            service,
            reader,
            events,
            streams: Arc::new(Semaphore::new(SSE_MAX_STREAMS)),
        }
    }
}

/// The eight trade operations, relative to `/v1` (paths/trades.yaml).
pub fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    TradesState: FromRef<S>,
{
    Router::new()
        .route("/trades", post(create_trade))
        .route("/trades/{id}", get(get_trade).patch(patch_trade))
        .route("/trades/{id}/events", get(stream_trade_events))
        .route("/trades/{id}/fix", post(fix_trade))
        .route("/trades/{id}/cancel", post(cancel_trade))
        .route("/trades/{id}/side-fix", post(side_fix_trade))
        .route("/trades/{id}/premium", post(set_trade_premium))
}

/// `Ok` value, or return the error as a problem response.
macro_rules! attempt {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(e) => return problem(&e),
        }
    };
}

/// `POST /trades` (createTrade).
async fn create_trade(
    State(st): State<TradesState>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let ctx = attempt!(write_ctx(&headers));
    let body = attempt!(
        read_body(body).and_then(|b| parse_body::<wire::TradeCreate>(
            &b,
            TRADE_FIELDS,
            CREATE_REQUIRED
        ))
    );
    let dto = attempt!(create_dto(body));
    trade_response(StatusCode::CREATED, st.service.create(&ctx, dto).await)
}

/// `GET /trades/{id}` (getTrade).
async fn get_trade(
    State(st): State<TradesState>,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let id = attempt!(trade_id(path));
    let view = attempt!(st.reader.get_view(id).await);
    body_response(StatusCode::OK, &view.trade, view.stock.as_ref())
}

/// `PATCH /trades/{id}` (patchTrade): every field passes through (FR-30).
async fn patch_trade(
    State(st): State<TradesState>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let req = attempt!(edit_req(&headers, path));
    let body = attempt!(read_body(body).and_then(|b| parse_body::<wire::TradePatch>(
        &b,
        TRADE_FIELDS,
        &[]
    )));
    let patch = attempt!(patch_dto(body));
    let result = st.service.edit(&req.ctx, req.id, req.expected, patch).await;
    trade_response(StatusCode::OK, result)
}

/// `POST /trades/{id}/fix` body (paths/trades.yaml fixTrade).
#[derive(Deserialize)]
struct FixBody {
    mcx_paise: wire::Money,
}

/// `POST /trades/{id}/fix` (fixTrade).
async fn fix_trade(
    State(st): State<TradesState>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let req = attempt!(edit_req(&headers, path));
    let body = attempt!(read_body(body).and_then(|b| parse_body::<FixBody>(
        &b,
        &[("mcx_paise", Kind::Str)],
        &["mcx_paise"]
    )));
    let mcx = attempt!(money(&body.mcx_paise, "mcx_paise"));
    let result = st.service.fix(&req.ctx, req.id, req.expected, mcx).await;
    trade_response(StatusCode::OK, result)
}

/// `POST /trades/{id}/cancel` (cancelTrade): empty body or `{}`.
async fn cancel_trade(
    State(st): State<TradesState>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let req = attempt!(edit_req(&headers, path));
    let body = attempt!(read_body(body));
    if !body.trim_ascii().is_empty() {
        attempt!(parse_body::<IgnoredAny>(&body, &[], &[]));
    }
    let result = st.service.cancel(&req.ctx, req.id, req.expected).await;
    trade_response(StatusCode::OK, result)
}

/// `POST /trades/{id}/side-fix` body (paths/trades.yaml sideFixTrade).
#[derive(Deserialize)]
struct SideFixBody {
    side: wire::TradeSide,
}

/// `POST /trades/{id}/side-fix` (sideFixTrade).
async fn side_fix_trade(
    State(st): State<TradesState>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let req = attempt!(edit_req(&headers, path));
    let body = attempt!(read_body(body).and_then(|b| parse_body::<SideFixBody>(
        &b,
        &[("side", Kind::Side)],
        &["side"]
    )));
    let side = match body.side {
        wire::TradeSide::Buy => Side::Buy,
        wire::TradeSide::Sell => Side::Sell,
    };
    let result = st
        .service
        .side_fix(&req.ctx, req.id, req.expected, side)
        .await;
    trade_response(StatusCode::OK, result)
}

/// `POST /trades/{id}/premium` body (paths/trades.yaml setTradePremium).
#[derive(Deserialize)]
struct PremiumBody {
    premium_paise: wire::Money,
}

/// `POST /trades/{id}/premium` (setTradePremium): an edit of `premium_paise` only.
async fn set_trade_premium(
    State(st): State<TradesState>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let req = attempt!(edit_req(&headers, path));
    let body = attempt!(read_body(body).and_then(|b| parse_body::<PremiumBody>(
        &b,
        &[("premium_paise", Kind::Str)],
        &["premium_paise"]
    )));
    let mut patch = TradePatch::default();
    patch.premium_paise = Some(attempt!(money(&body.premium_paise, "premium_paise")));
    let result = st.service.edit(&req.ctx, req.id, req.expected, patch).await;
    trade_response(StatusCode::OK, result)
}

/// `GET /trades/{id}/events` (streamTradeEvents).
async fn stream_trade_events(
    State(st): State<TradesState>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
) -> Response {
    let id = attempt!(trade_id(path));
    let Ok(permit) = st.streams.clone().try_acquire_owned() else {
        return problem(&Error::new(ErrorCode::Busy, "SSE stream cap reached"));
    };
    let after_seq = last_event_seq(&headers, id);
    let rx = attempt!(st.events.subscribe(id, after_seq));
    let body = SseBody::new(rx, after_seq, permit);
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        axum::body::Body::new(body),
    )
        .into_response()
}

/// `seq` from `Last-Event-ID: <trade_id>:<seq>` when it names this trade.
fn last_event_seq(headers: &HeaderMap, id: TradeId) -> Option<i64> {
    let raw = headers.get("last-event-id")?.to_str().ok()?;
    let (trade, seq) = raw.split_once(':')?;
    let trade = trade.parse::<i64>().ok()?;
    let seq = seq.parse::<i64>().ok()?;
    (trade == id.get()).then_some(seq)
}

/// SSE response body: `retry`, then `reallot` events, with `: ping` after `SSE_PING` idle.
/// Holds a stream permit until dropped; ends when the event channel closes.
struct SseBody {
    rx: mpsc::Receiver<TradeEvent>,
    after_seq: Option<i64>,
    ping: Interval,
    retry_sent: bool,
    _permit: OwnedSemaphorePermit,
}

impl SseBody {
    fn new(
        rx: mpsc::Receiver<TradeEvent>,
        after_seq: Option<i64>,
        permit: OwnedSemaphorePermit,
    ) -> SseBody {
        let mut ping = tokio::time::interval(SSE_PING);
        ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
        // The first tick would fire at once; start the idle timer instead.
        ping.reset();
        SseBody {
            rx,
            after_seq,
            ping,
            retry_sent: false,
            _permit: permit,
        }
    }
}

impl Body for SseBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let this = self.get_mut();
        if !this.retry_sent {
            this.retry_sent = true;
            return Poll::Ready(Some(Ok(Frame::data(Bytes::from_static(RETRY_FRAME)))));
        }
        loop {
            match this.rx.poll_recv(cx) {
                Poll::Ready(Some(ev)) => {
                    if this.after_seq.is_some_and(|after| ev.seq <= after) {
                        continue;
                    }
                    // An event with a state the contract cannot carry is skipped.
                    if let Some(frame) = event_frame(&ev) {
                        this.ping.reset();
                        return Poll::Ready(Some(Ok(Frame::data(frame))));
                    }
                }
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => break,
            }
        }
        match this.ping.poll_tick(cx) {
            Poll::Ready(_) => Poll::Ready(Some(Ok(Frame::data(Bytes::from_static(PING_FRAME))))),
            Poll::Pending => Poll::Pending,
        }
    }
}

/// `event: reallot` frame with `id: <trade_id>:<seq>` and `ReallotEvent` data.
fn event_frame(ev: &TradeEvent) -> Option<Bytes> {
    let reallot_state = match ev.reallot_state {
        ReallotState::Pending => wire::ReallotEventReallotState::Pending,
        ReallotState::Done => wire::ReallotEventReallotState::Done,
        _ => return None,
    };
    let data = serde_json::to_string(&wire::ReallotEvent {
        reallot_state,
        trade_id: ev.trade_id.get(),
        version: i64::from(ev.version.get()),
    })
    .ok()?;
    Some(Bytes::from(format!(
        "event: reallot\nid: {}:{}\ndata: {data}\n\n",
        ev.trade_id.get(),
        ev.seq
    )))
}

/// Context, id and expected version of an edit.
struct EditReq {
    ctx: WriteCtx,
    id: TradeId,
    expected: Version,
}

/// Checks `If-Match` first (428/1006 when missing, FR-10), then the path id, then the write headers.
fn edit_req(
    headers: &HeaderMap,
    path: Result<Path<String>, PathRejection>,
) -> Result<EditReq, Error> {
    let expected = if_match(headers)?;
    let id = trade_id(path)?;
    let ctx = write_ctx(headers)?;
    Ok(EditReq { ctx, id, expected })
}

/// `If-Match: 3` or `If-Match: "3"` as a version.
pub(crate) fn if_match(headers: &HeaderMap) -> Result<Version, Error> {
    let Some(raw) = headers.get(header::IF_MATCH) else {
        return Err(Error::new(
            ErrorCode::PreconditionRequired,
            "If-Match is required on edits",
        ));
    };
    raw.to_str()
        .ok()
        .and_then(parse_version)
        .map(Version::new)
        .ok_or_else(|| invalid(vec![FieldErr::new("If-Match", "version")]))
}

/// Bare or double-quoted decimal digits that fit an `i32`.
fn parse_version(raw: &str) -> Option<i32> {
    let digits = raw
        .strip_prefix('"')
        .and_then(|r| r.strip_suffix('"'))
        .unwrap_or(raw);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Path `{id}` as a trade id.
fn trade_id(path: Result<Path<String>, PathRejection>) -> Result<TradeId, Error> {
    path.ok()
        .and_then(|Path(raw)| raw.parse::<i64>().ok())
        .map(TradeId::new)
        .ok_or_else(|| invalid(vec![FieldErr::new("id", "integer")]))
}

/// `WriteCtx` from `X-Source`, `X-Actor` and `X-Msg-Id`; also requires `Idempotency-Key`
/// (04-lld/00-contracts-api §1). Every bad header is listed.
fn write_ctx(headers: &HeaderMap) -> Result<WriteCtx, Error> {
    let mut errs = Vec::new();
    if !matches!(header_str(headers, "idempotency-key"), Some(Some(k)) if !k.trim().is_empty()) {
        errs.push(FieldErr::new("Idempotency-Key", "required"));
    }
    let source = match header_str(headers, "x-source") {
        Some(Some("wa")) => Some((Source::Wa, "wa")),
        Some(Some("ui")) => Some((Source::Ui, "ui")),
        _ => {
            errs.push(FieldErr::new("X-Source", "enum"));
            None
        }
    };
    let actor = optional_header(headers, "x-actor", "X-Actor", &mut errs);
    let msg_id = optional_header(headers, "x-msg-id", "X-Msg-Id", &mut errs);
    let Some((source, name)) = source.filter(|_| errs.is_empty()) else {
        return Err(invalid(errs));
    };
    let mut ctx = WriteCtx::new(source, actor.unwrap_or_else(|| name.to_owned()));
    ctx.msg_id = msg_id;
    Ok(ctx)
}

/// `None` when absent, `Some(None)` when not visible ASCII.
fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<Option<&'a str>> {
    headers.get(name).map(|v| v.to_str().ok())
}

/// An optional header's value; present but empty or unreadable is a field error.
fn optional_header(
    headers: &HeaderMap,
    name: &str,
    path: &'static str,
    errs: &mut Vec<FieldErr>,
) -> Option<String> {
    match header_str(headers, name)? {
        Some(v) if !v.is_empty() => Some(v.to_owned()),
        _ => {
            errs.push(FieldErr::new(path, "string"));
            None
        }
    }
}

/// JSON type a body key must have before serde sees it.
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Int,
    Str,
    Qty,
    Side,
    Pricing,
}

impl Kind {
    fn accepts(self, v: &Value) -> bool {
        match self {
            Kind::Int => v.as_i64().is_some(),
            Kind::Str => v.is_string(),
            Kind::Qty => v.as_object().is_some_and(|o| {
                o.len() == 2
                    && o.get("value").is_some_and(Value::is_string)
                    && o.get("unit_code").is_some_and(Value::is_string)
            }),
            Kind::Side => v.as_str().is_some_and(|s| matches!(s, "buy" | "sell")),
            Kind::Pricing => v.as_str().is_some_and(|s| {
                matches!(
                    s,
                    "FIXED_MCX" | "UNFIXED_MCX_LATER" | "OUTRIGHT" | "SPOT_USD"
                )
            }),
        }
    }

    fn rule(self) -> &'static str {
        match self {
            Kind::Int => "integer",
            Kind::Str => "string",
            Kind::Qty => "qty",
            Kind::Side | Kind::Pricing => "enum",
        }
    }
}

/// `TradeCreate` / `TradePatch` keys (core-v1.yaml).
pub(crate) const TRADE_FIELDS: &[(&str, Kind)] = &[
    ("commodity_id", Kind::Int),
    ("counterparty_id", Kind::Int),
    ("duty_inr_per_unit_paise", Kind::Str),
    ("fx_usd_inr_e4", Kind::Str),
    ("gst_incl_price_paise", Kind::Str),
    ("mcx_paise", Kind::Str),
    ("premium_paise", Kind::Str),
    ("pricing_type", Kind::Pricing),
    ("promised_date", Kind::Str),
    ("qty", Kind::Qty),
    ("side", Kind::Side),
    ("spot_prem_usd_oz_e4", Kind::Str),
    ("spot_usd_oz_e4", Kind::Str),
    ("trade_type", Kind::Str),
];

/// `TradeCreate.required` (core-v1.yaml).
const CREATE_REQUIRED: &[&str] = &[
    "commodity_id",
    "counterparty_id",
    "pricing_type",
    "qty",
    "side",
    "trade_type",
];

/// The request body, or 1001 when it could not be read.
fn read_body(body: Result<Bytes, BytesRejection>) -> Result<Bytes, Error> {
    body.map_err(|_| invalid(vec![FieldErr::new("body", "read")]))
}

/// Parses a JSON object whose keys are all in `fields` with the right JSON type and that has
/// every `required` key, then deserialises it into `T`. Every bad key is listed.
pub(crate) fn parse_body<T: DeserializeOwned>(
    bytes: &[u8],
    fields: &[(&'static str, Kind)],
    required: &[&'static str],
) -> Result<T, Error> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| invalid(vec![FieldErr::new("body", "json")]))?;
    let Some(map) = value.as_object() else {
        return Err(invalid(vec![FieldErr::new("body", "object")]));
    };
    let mut errs = Vec::new();
    for (key, v) in map {
        match fields.iter().find(|(name, _)| name == key) {
            None => errs.push(FieldErr::new(key.clone(), "unknown")),
            Some((name, kind)) if !kind.accepts(v) => errs.push(FieldErr::new(*name, kind.rule())),
            Some(_) => {}
        }
    }
    for key in required {
        if !map.contains_key(*key) {
            errs.push(FieldErr::new(*key, "required"));
        }
    }
    if !errs.is_empty() {
        return Err(invalid(errs));
    }
    serde_json::from_value(value).map_err(|_| invalid(vec![FieldErr::new("body", "schema")]))
}

/// A base-10 `i64` wire string, or a field error.
fn int(raw: &str, path: &'static str, errs: &mut Vec<FieldErr>) -> Option<i64> {
    let n = raw.parse::<i64>().ok();
    if n.is_none() {
        errs.push(FieldErr::new(path, "i64"));
    }
    n
}

/// An optional `i64` wire string; `None` when absent or bad (bad also adds a field error).
fn opt_int(raw: Option<&str>, path: &'static str, errs: &mut Vec<FieldErr>) -> Option<i64> {
    raw.and_then(|r| int(r, path, errs))
}

/// One required money field.
fn money(raw: &str, path: &'static str) -> Result<Money, Error> {
    let mut errs = Vec::new();
    int(raw, path, &mut errs)
        .map(Money::from_paise)
        .ok_or_else(|| invalid(errs))
}

/// `{value, unit_code}` with an `i64` value.
fn unit_qty(q: wire::Qty, errs: &mut Vec<FieldErr>) -> Option<UnitQty> {
    int(&q.value, "qty.value", errs).map(|v| UnitQty::new(Qty::from_e4(v), q.unit_code))
}

/// An optional `promised_date`; a bad date adds a field error.
fn opt_date(raw: Option<&str>, errs: &mut Vec<FieldErr>) -> Option<IstDate> {
    let raw = raw?;
    let date = parse_date(raw);
    if date.is_none() {
        errs.push(FieldErr::new("promised_date", "date"));
    }
    date
}

/// A real calendar date in `YYYY-MM-DD` form.
fn parse_date(raw: &str) -> Option<IstDate> {
    let b = raw.as_bytes();
    if b.len() != 10 || b.get(4) != Some(&b'-') || b.get(7) != Some(&b'-') {
        return None;
    }
    let part = |from: usize, to: usize| -> Option<u32> {
        let p = raw.get(from..to)?;
        if !p.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        p.parse().ok()
    };
    let (year, month, day) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if day == 0 || day > last {
        return None;
    }
    Some(IstDate {
        year: i32::try_from(year).ok()?,
        month: u8::try_from(month).ok()?,
        day: u8::try_from(day).ok()?,
    })
}

/// Wire `TradeCreate` to the port DTO; every bad number or date is listed.
fn create_dto(b: wire::TradeCreate) -> Result<TradeCreate, Error> {
    let mut errs = Vec::new();
    let qty = unit_qty(b.qty, &mut errs);
    let premium = opt_int(b.premium_paise.as_deref(), "premium_paise", &mut errs);
    let mcx = opt_int(b.mcx_paise.as_deref(), "mcx_paise", &mut errs);
    let gst = opt_int(
        b.gst_incl_price_paise.as_deref(),
        "gst_incl_price_paise",
        &mut errs,
    );
    let duty = opt_int(
        b.duty_inr_per_unit_paise.as_deref(),
        "duty_inr_per_unit_paise",
        &mut errs,
    );
    let spot = opt_int(b.spot_usd_oz_e4.as_deref(), "spot_usd_oz_e4", &mut errs);
    let spot_prem = opt_int(
        b.spot_prem_usd_oz_e4.as_deref(),
        "spot_prem_usd_oz_e4",
        &mut errs,
    );
    let fx = opt_int(b.fx_usd_inr_e4.as_deref(), "fx_usd_inr_e4", &mut errs);
    let promised = opt_date(b.promised_date.as_deref(), &mut errs);
    let Some(qty) = qty.filter(|_| errs.is_empty()) else {
        return Err(invalid(errs));
    };
    let side = match b.side {
        wire::TradeCreateSide::Buy => Side::Buy,
        wire::TradeCreateSide::Sell => Side::Sell,
    };
    let pricing = match b.pricing_type {
        wire::TradeCreatePricingType::FixedMcx => PricingType::FixedMcx,
        wire::TradeCreatePricingType::UnfixedMcxLater => PricingType::UnfixedMcxLater,
        wire::TradeCreatePricingType::Outright => PricingType::Outright,
        wire::TradeCreatePricingType::SpotUsd => PricingType::SpotUsd,
    };
    let mut t = TradeCreate::new(
        side,
        pricing,
        b.trade_type,
        PartyId::new(b.counterparty_id),
        CommodityId::new(b.commodity_id),
        qty,
    );
    t.premium_paise = premium.map(Money::from_paise);
    t.mcx_paise = mcx.map(Money::from_paise);
    t.gst_incl_price_paise = gst.map(Money::from_paise);
    t.duty_inr_per_unit_paise = duty.map(Money::from_paise);
    t.spot_usd_oz_e4 = spot;
    t.spot_prem_usd_oz_e4 = spot_prem;
    t.fx_usd_inr_e4 = fx;
    t.promised_date = promised;
    Ok(t)
}

/// Wire `TradePatch` to the port DTO: all 14 fields map across, none is dropped (FR-30).
pub(crate) fn patch_dto(b: wire::TradePatch) -> Result<TradePatch, Error> {
    let mut errs = Vec::new();
    let mut p = TradePatch::default();
    p.qty = b.qty.and_then(|q| unit_qty(q, &mut errs));
    p.premium_paise =
        opt_int(b.premium_paise.as_deref(), "premium_paise", &mut errs).map(Money::from_paise);
    p.mcx_paise = opt_int(b.mcx_paise.as_deref(), "mcx_paise", &mut errs).map(Money::from_paise);
    p.gst_incl_price_paise = opt_int(
        b.gst_incl_price_paise.as_deref(),
        "gst_incl_price_paise",
        &mut errs,
    )
    .map(Money::from_paise);
    p.duty_inr_per_unit_paise = opt_int(
        b.duty_inr_per_unit_paise.as_deref(),
        "duty_inr_per_unit_paise",
        &mut errs,
    )
    .map(Money::from_paise);
    p.spot_usd_oz_e4 = opt_int(b.spot_usd_oz_e4.as_deref(), "spot_usd_oz_e4", &mut errs);
    p.spot_prem_usd_oz_e4 = opt_int(
        b.spot_prem_usd_oz_e4.as_deref(),
        "spot_prem_usd_oz_e4",
        &mut errs,
    );
    p.fx_usd_inr_e4 = opt_int(b.fx_usd_inr_e4.as_deref(), "fx_usd_inr_e4", &mut errs);
    p.promised_date = opt_date(b.promised_date.as_deref(), &mut errs);
    if !errs.is_empty() {
        return Err(invalid(errs));
    }
    p.side = b.side.map(|s| match s {
        wire::TradePatchSide::Buy => Side::Buy,
        wire::TradePatchSide::Sell => Side::Sell,
    });
    p.pricing_type = b.pricing_type.map(|t| match t {
        wire::TradePatchPricingType::FixedMcx => PricingType::FixedMcx,
        wire::TradePatchPricingType::UnfixedMcxLater => PricingType::UnfixedMcxLater,
        wire::TradePatchPricingType::Outright => PricingType::Outright,
        wire::TradePatchPricingType::SpotUsd => PricingType::SpotUsd,
    });
    p.trade_type = b.trade_type;
    p.counterparty_id = b.counterparty_id.map(PartyId::new);
    p.commodity_id = b.commodity_id.map(CommodityId::new);
    Ok(p)
}

/// 422 VALIDATION listing `fields` (04-lld/00-error-codes §1).
fn invalid(fields: Vec<FieldErr>) -> Error {
    let mut e = Error::new(ErrorCode::Validation, "request validation failed");
    e.fields.extend(fields);
    e
}

/// Port `Trade` as the wire `Trade`.
fn trade_body(t: &Trade) -> Result<wire::Trade, Error> {
    let unknown = |what: &str| Error::new(ErrorCode::Internal, format!("unknown trade {what}"));
    let side = match t.side {
        Side::Buy => wire::TradeSide::Buy,
        Side::Sell => wire::TradeSide::Sell,
        _ => return Err(unknown("side")),
    };
    let pricing_type = match t.pricing_type {
        PricingType::FixedMcx => wire::TradePricingType::FixedMcx,
        PricingType::UnfixedMcxLater => wire::TradePricingType::UnfixedMcxLater,
        PricingType::Outright => wire::TradePricingType::Outright,
        PricingType::SpotUsd => wire::TradePricingType::SpotUsd,
        _ => return Err(unknown("pricing_type")),
    };
    let reallot_state = match t.reallot_state {
        ReallotState::Pending => wire::TradeReallotState::Pending,
        ReallotState::Done => wire::TradeReallotState::Done,
        _ => return Err(unknown("reallot_state")),
    };
    let paise = |m: Option<Money>| m.map(|m| m.paise().to_string());
    let e4 = |n: Option<i64>| n.map(|n| n.to_string());
    Ok(wire::Trade {
        allotted_bars: None,
        commodity_id: t.commodity_id.get(),
        counterparty_id: t.counterparty_id.get(),
        duty_inr_per_unit_paise: paise(t.duty_inr_per_unit_paise),
        fx_usd_inr_e4: e4(t.fx_usd_inr_e4),
        gst_incl_price_paise: paise(t.gst_incl_price_paise),
        id: t.id.get(),
        mcx_paise: paise(t.mcx_paise),
        premium_paise: paise(t.premium_paise),
        peti_count: None,
        pricing_type,
        promised_date: t
            .promised_date
            .map(|d| format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)),
        qty: wire::Qty {
            unit_code: t.qty.unit_code.clone(),
            value: t.qty.value.e4().to_string(),
        },
        reallot_state,
        r#ref: t.r#ref.clone(),
        side,
        spot_prem_usd_oz_e4: e4(t.spot_prem_usd_oz_e4),
        spot_usd_oz_e4: e4(t.spot_usd_oz_e4),
        trade_type: t.trade_type.clone(),
        version: i64::from(t.version.get()),
    })
}

/// `stock` as the wire `peti_count` and `allotted_bars` (CR-121).
fn stock_body(b: &mut wire::Trade, stock: &TradeStock) {
    b.peti_count = stock.peti_count.map(i64::from);
    b.allotted_bars = Some(
        stock
            .allotted_bars
            .iter()
            .map(|bar| wire::TradeAllottedBarsItem {
                bar_id: bar.bar_id.get(),
                bar_no: bar.bar_no.clone(),
                weight: wire::Qty {
                    unit_code: bar.weight.unit_code.clone(),
                    value: bar.weight.value.e4().to_string(),
                },
            })
            .collect(),
    );
}

/// A port result as `Trade` JSON with `ETag: <version>`, or a problem.
fn trade_response(status: StatusCode, result: Result<Trade, Error>) -> Response {
    let trade = attempt!(result);
    body_response(status, &trade, None)
}

/// `trade` (plus `stock`, when given) as `Trade` JSON with `ETag: <version>`, or a problem.
fn body_response(status: StatusCode, trade: &Trade, stock: Option<&TradeStock>) -> Response {
    let body = attempt!(trade_body(trade).and_then(|mut b| {
        if let Some(s) = stock {
            stock_body(&mut b, s);
        }
        serde_json::to_vec(&b)
            .map_err(|_| Error::new(ErrorCode::Internal, "trade body did not serialise"))
    }));
    (
        status,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            ),
            (header::ETAG, HeaderValue::from(trade.version.get())),
        ],
        body,
    )
        .into_response()
}

/// `application/problem+json` for a port or route error (04-lld/00-error-codes §1). A code with
/// no HTTP status (`AI_EXHAUSTED`) or an unknown code is a bug and goes out as 500 INTERNAL.
fn problem(err: &Error) -> Response {
    let mapped = WireCode::ALL
        .iter()
        .copied()
        .find(|c| *c as u16 == err.code.num())
        .and_then(|c| c.http().map(|status| (c, status)));
    let (code, status, kept) = match mapped {
        Some((code, status)) => (code, status, true),
        None => (WireCode::INTERNAL, 500, false),
    };
    let detail = if kept {
        err.detail.to_string()
    } else {
        format!("{}: {}", err.code.as_str(), err.detail)
    };
    let fields = (kept && !err.fields.is_empty()).then(|| {
        err.fields
            .iter()
            .map(|f| wire::ProblemFieldsItem {
                path: f.path.to_string(),
                rule: f.rule.to_string(),
            })
            .collect()
    });
    let body = wire::Problem {
        ask_id: err.ask_id.filter(|_| kept).map(|a| a.get().to_string()),
        code: serde_json::from_value(Value::String(code.code().to_owned()))
            .unwrap_or(wire::ProblemCode::Internal),
        code_num: i64::from(code as u16),
        detail: Some(detail),
        fields,
        retry_after_ms: matches!(code, WireCode::QUORUM_LOST | WireCode::BUSY)
            .then_some(RETRY_AFTER_MS),
        status: i64::from(status),
        title: code.code().to_owned(),
        trace_id: format!("{:016x}", TRACE_SEQ.fetch_add(1, Ordering::Relaxed)),
        r#type: format!("urn:toolaah:err:{}", code.code()),
    };
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        [(header::CONTENT_TYPE, "application/problem+json")],
        serde_json::to_vec(&body).unwrap_or_default(),
    )
        .into_response()
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[test]
    fn trades_sse_ping_every_15s() {
        assert_eq!(SSE_PING, Duration::from_secs(15));
        assert_eq!(PING_FRAME, b": ping\n\n");
        assert_eq!(RETRY_FRAME, b"retry: 2000\n\n");
    }

    #[test]
    fn trades_dates_and_versions() {
        assert_eq!(
            parse_date("2028-02-29"),
            Some(IstDate {
                year: 2028,
                month: 2,
                day: 29
            })
        );
        for bad in [
            "2027-02-29",
            "2026-13-01",
            "2026-00-10",
            "2026-1-01",
            "2026/01/01",
            "+026-01-01",
        ] {
            assert_eq!(parse_date(bad), None, "{bad}");
        }
        assert_eq!(parse_version("7"), Some(7));
        assert_eq!(parse_version("\"7\""), Some(7));
        for bad in ["", "\"\"", "+7", "7 ", "W/\"7\"", "2147483648"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
    }
}
