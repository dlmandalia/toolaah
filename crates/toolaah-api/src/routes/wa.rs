//! M25 WA bridge routes: `POST /wa/inbound`, `GET /wa/outbox`, `POST /wa/outbox/{id}/ack`
//! (contracts/openapi/paths/wa.yaml; FR-5, NFR-17).
//!
//! The routes parse, check and forward: one port or seam call per request, no claim, retry or
//! wait here. Every route needs the bridge bearer (core-v1.yaml `bridgeBearer`). A replay comes
//! back as 200 with the stored body and `Idempotent-Replay: true` (NFR-17). Message text is
//! data: it is forwarded unread and never logged. Every error is a problem body
//! (04-lld/00-error-codes.md §1) and nothing is called after a failed check or a port `Err`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection, QueryRejection};
use axum::extract::{FromRef, Path, Query, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Map, Value};
use toolaah_ports::{
    Error, InboundAck, UtcTime, WaAck, WaFlow, WaInbound, WaOutKind, WaOutboxPage,
};
use toolaah_types::{AskId, OutboxId};

use crate::r#gen::error_code::ErrorCode;
use crate::r#gen::openapi::{Problem, ProblemCode, ProblemFieldsItem};
use crate::r#gen::schemas;

/// Server side of `WaBridge::outbox/ack` (paths/wa.yaml); M21 / U2.08 supply it in W2.
pub trait WaOutboxSource: Send + Sync {
    /// `GET /wa/outbox?cursor&wait_ms`; the wait happens behind this call, not in the route.
    fn outbox(
        &self,
        cursor: Option<String>,
        wait_ms: u32,
    ) -> Pin<Box<dyn Future<Output = Result<WaOutboxPage, Error>> + Send + '_>>;
    /// `POST /wa/outbox/{id}/ack`; dedupe on the outbox id is the implementation's job.
    fn ack(
        &self,
        id: OutboxId,
        ack: WaAck,
    ) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + '_>>;
}

/// Bridge bearer check (core-v1.yaml `bridgeBearer`). Core-bin supplies a constant-time compare
/// against the secret file; the routes never read the secret or echo the token.
pub trait BridgeAuth: Send + Sync {
    /// True when `token` is the bridge token.
    fn verify(&self, token: &str) -> bool;
}

/// State for the `/wa/*` routes.
#[derive(Clone)]
pub struct WaState {
    flow: Arc<dyn WaFlow>,
    outbox: Arc<dyn WaOutboxSource>,
    auth: Arc<dyn BridgeAuth>,
}

impl WaState {
    /// Builds the state from the M24 port, the outbox seam and the bearer check.
    pub fn new(
        flow: Arc<dyn WaFlow>,
        outbox: Arc<dyn WaOutboxSource>,
        auth: Arc<dyn BridgeAuth>,
    ) -> WaState {
        WaState { flow, outbox, auth }
    }
}

/// `/wa/inbound`, `/wa/outbox` and `/wa/outbox/{id}/ack`, relative to `/v1`.
pub fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    WaState: FromRef<S>,
{
    Router::new()
        .route("/wa/inbound", post(inbound))
        .route("/wa/outbox", get(outbox))
        .route("/wa/outbox/{id}/ack", post(ack))
}

async fn inbound(
    State(st): State<WaState>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    inbound_inner(&st, &headers, body)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn inbound_inner(
    st: &WaState,
    headers: &HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Reject> {
    require_bearer(headers, st.auth.as_ref())?;
    require_header(headers, "Idempotency-Key")?;
    let elapsed_ms = header_u32(headers, "X-Elapsed-Ms")?;
    let budget_ms = header_u32(headers, "X-Budget-Ms")?;
    let obj = json_object(body)?;
    check_fields(&obj, INBOUND_FIELDS)?;
    let wire: schemas::WaInbound = from_object(obj)?;
    let mut msg = WaInbound::new(
        wire.msg_id,
        wire.chat_jid,
        wire.sender,
        time_field("ts", &wire.ts)?,
        wire.edited,
    );
    msg.text = wire.text;
    msg.media_ref = wire.media_ref;
    msg.reply_to_msg_id = wire.reply_to_msg_id;
    match st.flow.inbound(msg, elapsed_ms, budget_ms).await {
        Ok(InboundAck::Accepted { eyes }) => Ok(json_response(
            StatusCode::ACCEPTED,
            serde_json::json!({"state": "IN_PROGRESS", "eyes": eyes}).to_string(),
        )),
        Ok(InboundAck::Replay(stored)) => {
            let body = stored.result.unwrap_or_else(|| "{}".to_owned());
            let mut res = json_response(StatusCode::OK, body);
            res.headers_mut()
                .insert("idempotent-replay", HeaderValue::from_static("true"));
            Ok(res)
        }
        Ok(_) => Err(internal("unknown inbound outcome")),
        Err(e) => Err(port_problem(&e)),
    }
}

async fn outbox(
    State(st): State<WaState>,
    headers: HeaderMap,
    query: Result<Query<HashMap<String, String>>, QueryRejection>,
) -> Response {
    outbox_inner(&st, &headers, query)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn outbox_inner(
    st: &WaState,
    headers: &HeaderMap,
    query: Result<Query<HashMap<String, String>>, QueryRejection>,
) -> Result<Response, Reject> {
    require_bearer(headers, st.auth.as_ref())?;
    let Query(mut query) = query.map_err(|_| invalid("query", "format"))?;
    let cursor = query.remove("cursor");
    let wait_ms = match query.get("wait_ms") {
        None => 0,
        Some(raw) => {
            let v: u32 = raw.parse().map_err(|_| invalid("wait_ms", "integer"))?;
            if v > 25_000 {
                return Err(invalid("wait_ms", "maximum"));
            }
            v
        }
    };
    let page = st
        .outbox
        .outbox(cursor, wait_ms)
        .await
        .map_err(|e| port_problem(&e))?;
    let mut items = Vec::with_capacity(page.items.len());
    for item in page.items {
        let kind = match item.kind {
            WaOutKind::Reply => schemas::WaOutboxItemKind::Reply,
            WaOutKind::React => schemas::WaOutboxItemKind::React,
            WaOutKind::File => schemas::WaOutboxItemKind::File,
            WaOutKind::Holding => schemas::WaOutboxItemKind::Holding,
            _ => return Err(internal("unknown outbox kind")),
        };
        items.push(schemas::WaOutboxItem {
            chat_jid: item.chat_jid,
            claim_key: item.claim_key,
            doc_ref: item.doc_ref,
            emoji: item.emoji,
            id: item.id.get(),
            kind,
            reply_to: item.reply_to,
            text: item.text,
        });
    }
    let wire = schemas::WaOutbox {
        items,
        next_cursor: page.next_cursor,
    };
    let body = serde_json::to_string(&wire).map_err(|_| internal("outbox encode"))?;
    Ok(json_response(StatusCode::OK, body))
}

async fn ack(
    State(st): State<WaState>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    ack_inner(&st, &headers, id, body)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn ack_inner(
    st: &WaState,
    headers: &HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Reject> {
    require_bearer(headers, st.auth.as_ref())?;
    require_header(headers, "Idempotency-Key")?;
    let id = OutboxId::new(path_id(id)?);
    let obj = json_object(body)?;
    check_fields(&obj, ACK_FIELDS)?;
    let wire: schemas::WaAck = from_object(obj)?;
    let ack = WaAck::new(
        wire.gowa_msg_id,
        time_field("sent_at", &wire.sent_at)?,
        time_field("t0", &wire.t0)?,
        time_field("t1", &wire.t1)?,
        time_field("t7", &wire.t7)?,
    );
    st.outbox.ack(id, ack).await.map_err(|e| port_problem(&e))?;
    Ok(StatusCode::OK.into_response())
}

// ---- request checks (shared with `asks.rs`) ------------------------------------------------

/// Shape of one body field for `check_fields`.
#[derive(Clone, Copy)]
enum Kind {
    /// Non-empty string.
    NonEmpty,
    /// Any string.
    Str,
    /// RFC 3339 date-time string.
    Time,
    /// Boolean.
    Bool,
}

/// `(name, kind, required)` for the `postWaInbound` body (paths/wa.yaml).
const INBOUND_FIELDS: &[(&str, Kind, bool)] = &[
    ("msg_id", Kind::NonEmpty, true),
    ("chat_jid", Kind::NonEmpty, true),
    ("sender", Kind::NonEmpty, true),
    ("ts", Kind::Time, true),
    ("text", Kind::Str, false),
    ("media_ref", Kind::Str, false),
    ("reply_to_msg_id", Kind::Str, false),
    ("edited", Kind::Bool, true),
];

/// `(name, kind, required)` for the `ackWaOutbox` body (paths/wa.yaml).
const ACK_FIELDS: &[(&str, Kind, bool)] = &[
    ("gowa_msg_id", Kind::NonEmpty, true),
    ("sent_at", Kind::Time, true),
    ("t0", Kind::Time, true),
    ("t1", Kind::Time, true),
    ("t7", Kind::Time, true),
];

/// Checks a closed object: no unknown keys, required keys present, each value of its kind.
fn check_fields(obj: &Map<String, Value>, spec: &[(&str, Kind, bool)]) -> Result<(), Reject> {
    if let Some(key) = obj.keys().find(|k| !spec.iter().any(|(n, _, _)| n == k)) {
        return Err(invalid(key, "unknown"));
    }
    for &(name, kind, required) in spec {
        let Some(v) = obj.get(name) else {
            if required {
                return Err(invalid(name, "required"));
            }
            continue;
        };
        let ok = match kind {
            Kind::NonEmpty => {
                let s = v.as_str().ok_or_else(|| invalid(name, "type"))?;
                if s.is_empty() {
                    return Err(invalid(name, "min_length"));
                }
                true
            }
            Kind::Str => v.is_string(),
            Kind::Time => {
                let s = v.as_str().ok_or_else(|| invalid(name, "type"))?;
                time_field(name, s)?;
                true
            }
            Kind::Bool => v.is_boolean(),
        };
        if !ok {
            return Err(invalid(name, "type"));
        }
    }
    Ok(())
}

fn from_object<T: serde::de::DeserializeOwned>(obj: Map<String, Value>) -> Result<T, Reject> {
    serde_json::from_value(Value::Object(obj)).map_err(|_| invalid("body", "schema"))
}

fn time_field(name: &str, s: &str) -> Result<UtcTime, Reject> {
    parse_rfc3339(s).ok_or_else(|| invalid(name, "date-time"))
}

/// Reads the body as a JSON object; anything else is 422 on `body`.
pub(crate) fn json_object(
    body: Result<Bytes, BytesRejection>,
) -> Result<Map<String, Value>, Reject> {
    let bytes = body.map_err(|r| {
        if r.status() == StatusCode::PAYLOAD_TOO_LARGE {
            problem(
                ErrorCode::PAYLOAD_TOO_LARGE,
                "body too large",
                Vec::new(),
                None,
            )
        } else {
            invalid("body", "read")
        }
    })?;
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(obj)) => Ok(obj),
        Ok(_) => Err(invalid("body", "object")),
        Err(_) => Err(invalid("body", "json")),
    }
}

/// `{id}` as a positive integer; otherwise 422 on `id`.
pub(crate) fn path_id(id: Result<Path<String>, PathRejection>) -> Result<i64, Reject> {
    let Path(raw) = id.map_err(|_| invalid("id", "integer"))?;
    match raw.parse::<i64>() {
        Ok(v) if v > 0 => Ok(v),
        _ => Err(invalid("id", "minimum")),
    }
}

/// A present, non-empty, visible-ASCII header; otherwise 422 naming it.
pub(crate) fn require_header<'h>(headers: &'h HeaderMap, name: &str) -> Result<&'h str, Reject> {
    optional_header(headers, name)?.ok_or_else(|| invalid(name, "required"))
}

/// `None` when absent; 422 naming it when present but empty or not visible ASCII.
pub(crate) fn optional_header<'h>(
    headers: &'h HeaderMap,
    name: &str,
) -> Result<Option<&'h str>, Reject> {
    match headers.get(name) {
        None => Ok(None),
        Some(v) => match v.to_str() {
            Ok(s) if !s.is_empty() => Ok(Some(s)),
            Ok(_) => Err(invalid(name, "required")),
            Err(_) => Err(invalid(name, "format")),
        },
    }
}

fn header_u32(headers: &HeaderMap, name: &str) -> Result<u32, Reject> {
    require_header(headers, name)?
        .parse()
        .map_err(|_| invalid(name, "integer"))
}

/// True when an `Authorization` header with the `Bearer` scheme is present.
pub(crate) fn has_bearer(headers: &HeaderMap) -> bool {
    headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(' ').next())
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("bearer"))
}

/// `Authorization: Bearer <token>` accepted by `auth`; anything else is 401 / 1005.
pub(crate) fn require_bearer(headers: &HeaderMap, auth: &dyn BridgeAuth) -> Result<(), Reject> {
    let token = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim())
        .filter(|token| !token.is_empty());
    match token {
        Some(token) if auth.verify(token) => Ok(()),
        _ => Err(problem(
            ErrorCode::UNAUTHORIZED,
            "bridge bearer missing or wrong",
            Vec::new(),
            None,
        )),
    }
}

// ---- problem bodies (shared with `asks.rs`) ------------------------------------------------

/// 422 / 1001 `VALIDATION` with one `fields[]` entry.
pub(crate) fn invalid(path: &str, rule: &str) -> Reject {
    problem(
        ErrorCode::VALIDATION,
        "request check failed",
        vec![ProblemFieldsItem {
            path: path.to_owned(),
            rule: rule.to_owned(),
        }],
        None,
    )
}

/// 500 / 9001 `INTERNAL`.
pub(crate) fn internal(detail: &str) -> Reject {
    problem(ErrorCode::INTERNAL, detail, Vec::new(), None)
}

/// Problem body for a port or seam `Err`; a code with no HTTP status becomes 500 / 9001.
pub(crate) fn port_problem(e: &Error) -> Reject {
    let num = e.code.num();
    let code = ErrorCode::ALL
        .iter()
        .copied()
        .find(|c| *c as u16 == num)
        .filter(|c| c.http().is_some())
        .unwrap_or(ErrorCode::INTERNAL);
    let fields = e
        .fields
        .iter()
        .map(|f| ProblemFieldsItem {
            path: f.path.to_string(),
            rule: f.rule.to_string(),
        })
        .collect();
    problem(code, &e.detail, fields, e.ask_id)
}

/// A route-raised or port error, sent as a problem body; boxed to keep `Result`s small.
pub(crate) struct Reject(Box<Problem>);

impl IntoResponse for Reject {
    fn into_response(self) -> Response {
        let status = u16::try_from(self.0.status)
            .ok()
            .and_then(|s| StatusCode::from_u16(s).ok())
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let text = serde_json::to_string(&*self.0).unwrap_or_else(|_| "{}".to_owned());
        let mut res = (status, text).into_response();
        res.headers_mut().insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        res
    }
}

/// `application/problem+json` body (04-lld/00-error-codes.md §1).
pub(crate) fn problem(
    code: ErrorCode,
    detail: &str,
    fields: Vec<ProblemFieldsItem>,
    ask_id: Option<AskId>,
) -> Reject {
    let wire_code = serde_json::from_value::<ProblemCode>(Value::String(code.code().to_owned()));
    let (code, wire_code) = match wire_code {
        Ok(w) if code.http().is_some() => (code, w),
        _ => (ErrorCode::INTERNAL, ProblemCode::Internal),
    };
    let retry_after_ms = matches!(code, ErrorCode::QUORUM_LOST | ErrorCode::BUSY).then_some(1000);
    Reject(Box::new(Problem {
        ask_id: ask_id.map(|a| a.get().to_string()),
        code: wire_code,
        code_num: i64::from(code as u16),
        detail: Some(detail.to_owned()),
        fields: (!fields.is_empty()).then_some(fields),
        retry_after_ms,
        status: i64::from(code.http().unwrap_or(500)),
        title: code.code().to_owned(),
        trace_id: trace_id(),
        r#type: format!("urn:toolaah:err:{}", code.code()),
    }))
}

/// Per-process unique trace id: process id plus a counter.
fn trace_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!(
        "{:x}-{:x}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn json_response(status: StatusCode, body: String) -> Response {
    let mut res = (status, body).into_response();
    res.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    res
}

// ---- RFC 3339 ------------------------------------------------------------------------------

/// Parses `YYYY-MM-DDTHH:MM:SS[.frac](Z|±HH:MM)`; fractions past microseconds are truncated.
fn parse_rfc3339(s: &str) -> Option<UtcTime> {
    let b = s.as_bytes();
    let year = digits(s, 0, 4)?;
    let month = digits(s, 5, 2)?;
    let day = digits(s, 8, 2)?;
    let hour = digits(s, 11, 2)?;
    let min = digits(s, 14, 2)?;
    let sec = digits(s, 17, 2)?;
    if b.get(4) != Some(&b'-')
        || b.get(7) != Some(&b'-')
        || !matches!(b.get(10), Some(b'T' | b't'))
        || b.get(13) != Some(&b':')
        || b.get(16) != Some(&b':')
    {
        return None;
    }
    if !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || hour > 23
        || min > 59
        || sec > 59
    {
        return None;
    }
    let mut rest = s.get(19..)?;
    let mut micros = 0_i64;
    if let Some(frac) = rest.strip_prefix('.') {
        let n = frac.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 {
            return None;
        }
        for (i, d) in frac
            .bytes()
            .take(6)
            .take_while(u8::is_ascii_digit)
            .enumerate()
        {
            let place = 10_i64.pow(5 - u32::try_from(i).ok()?);
            micros += i64::from(d - b'0') * place;
        }
        rest = frac.get(n..)?;
    }
    let offset_s = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes().first() {
                Some(b'+') => 1,
                Some(b'-') => -1,
                _ => return None,
            };
            if rest.len() != 6 || rest.as_bytes().get(3) != Some(&b':') {
                return None;
            }
            let oh = digits(rest, 1, 2)?;
            let om = digits(rest, 4, 2)?;
            if oh > 23 || om > 59 {
                return None;
            }
            sign * (oh * 3600 + om * 60)
        }
    };
    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3600 + min * 60 + sec - offset_s;
    Some(UtcTime::from_unix_micros(secs * 1_000_000 + micros))
}

/// `len` ASCII digits at byte `at` as a number.
fn digits(s: &str, at: usize, len: usize) -> Option<i64> {
    let part = s.get(at..at + len)?;
    if !part.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date (H. Hinnant, `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::parse_rfc3339;

    /// 2026-11-27T10:15:00Z in microseconds since the Unix epoch.
    const TS: i64 = 1_795_774_500_000_000;

    fn micros(s: &str) -> Option<i64> {
        parse_rfc3339(s).map(|t| t.unix_micros())
    }

    #[test]
    fn wa_asks_rfc3339_accepts_z_offset_and_fraction() {
        assert_eq!(micros("2026-11-27T10:15:00Z"), Some(TS));
        assert_eq!(micros("2026-11-27T15:45:00+05:30"), Some(TS));
        assert_eq!(micros("2026-11-27T05:15:00-05:00"), Some(TS));
        assert_eq!(micros("2026-11-27T10:15:00.120Z"), Some(TS + 120_000));
        assert_eq!(micros("2026-11-27T10:15:00.1234569Z"), Some(TS + 123_456));
        assert_eq!(micros("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(micros("2024-02-29T00:00:00z"), Some(1_709_164_800_000_000));
    }

    #[test]
    fn wa_asks_rfc3339_rejects_bad_input() {
        assert_eq!(micros("2026-11-27T10:15:00"), None);
        assert_eq!(micros("2026-13-27T10:15:00Z"), None);
        assert_eq!(micros("2026-00-27T10:15:00Z"), None);
        assert_eq!(micros("2026-02-29T10:15:00Z"), None);
        assert_eq!(micros("yesterday"), None);
        assert_eq!(micros(""), None);
        assert_eq!(micros("2026-11-27 10:15:00Z"), None);
        assert_eq!(micros("2026-11-27T10:15:00.Z"), None);
        assert_eq!(micros("2026-11-27T10:15:00+0530"), None);
        assert_eq!(micros("2026-11-27T24:00:00Z"), None);
        assert_eq!(micros("2026-11-27T10:15:00Zjunk"), None);
    }
}
