//! M25 stock routes (U1.61, CR-049): `POST /receipts`, `POST /bars/{id}/same-distinct` and
//! `PATCH /bars/{id}` (contracts/openapi/paths/stock.yaml), each one call on the M10
//! `StockService` port.
//!
//! Also holds the request and problem helpers `routes/alloc.rs` reuses: write headers to
//! `WriteCtx`, JSON body checks, and RFC 9457 bodies (04-lld/00-error-codes §1). Every request
//! error is answered before the port is called; replay, If-Match and load shedding belong to the
//! edge stack (U1.64).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{FromRef, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{patch, post};
use serde_json::{Map, Value, json};
use toolaah_ports::{
    Bar, BarIn, BarPatch, Error, ErrorCode as PortCode, FieldErr, Source, StockService, UnitQty,
    WriteCtx,
};
use toolaah_types::{BarId, Qty, TradeId};

use crate::r#gen::error_code::ErrorCode;
use crate::r#gen::openapi::{Problem, ProblemCode, ProblemFieldsItem};
use crate::routes::trades::if_match;

/// Routes relative to the `/v1` base (paths/stock.yaml).
pub fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    Arc<dyn StockService>: FromRef<S>,
{
    Router::new()
        .route("/receipts", post(create_receipt))
        .route("/bars/{id}", patch(patch_bar))
        .route("/bars/{id}/same-distinct", post(same_distinct))
}

async fn create_receipt(
    State(svc): State<Arc<dyn StockService>>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let trace = trace_id(&headers);
    let mut errs = Vec::new();
    let ctx = write_ctx(&headers, &mut errs);
    let (trade_id, bars) = match json_object(&headers, body, &mut errs) {
        Ok(Some(obj)) => (
            trade_id(&obj, &mut errs),
            bars(&obj, receipt_bar, &mut errs),
        ),
        Ok(None) => (None, None),
        Err(resp) => return *resp,
    };
    match (ctx, trade_id, bars) {
        (Some(ctx), Some(trade_id), Some(bars)) if errs.is_empty() => {
            match svc.receipt(&ctx, trade_id, bars).await {
                Ok(id) => Json(json!({ "receipt_id": id.get() })).into_response(),
                Err(err) => problem(&err, &trace),
            }
        }
        _ => invalid(errs, &trace),
    }
}

async fn same_distinct(
    State(svc): State<Arc<dyn StockService>>,
    headers: HeaderMap,
    path: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let trace = trace_id(&headers);
    let mut errs = Vec::new();
    let ctx = write_ctx(&headers, &mut errs);
    let id = path
        .ok()
        .and_then(|Path(raw)| raw.parse::<i64>().ok())
        .map(BarId::new);
    if id.is_none() {
        errs.push(FieldErr::new("id", "type"));
    }
    let bars = match json_object(&headers, body, &mut errs) {
        Ok(obj) => obj.and_then(|obj| bars(&obj, bar, &mut errs)),
        Err(resp) => return *resp,
    };
    match (ctx, id, bars) {
        (Some(ctx), Some(id), Some(bars)) if errs.is_empty() => {
            match svc.dup_bar(&ctx, id, bars).await {
                Ok(()) => Json(json!({ "bar_id": id.get() })).into_response(),
                Err(err) => problem(&err, &trace),
            }
        }
        _ => invalid(errs, &trace),
    }
}

/// `PATCH /bars/{id}` (patchBar): `If-Match` first (428/1006 when missing), then the path id, the
/// write headers and the body; answers the bar with `ETag: <version>`
/// (04-lld/00-contracts-api §1, §4).
async fn patch_bar(
    State(svc): State<Arc<dyn StockService>>,
    headers: HeaderMap,
    path: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let trace = trace_id(&headers);
    let expected = match if_match(&headers) {
        Ok(version) => version,
        Err(err) => return problem(&err, &trace),
    };
    let mut errs = Vec::new();
    let id = path
        .ok()
        .and_then(|Path(raw)| raw.parse::<i64>().ok())
        .map(BarId::new);
    if id.is_none() {
        errs.push(FieldErr::new("id", "type"));
    }
    let ctx = write_ctx(&headers, &mut errs);
    let patch = match json_object(&headers, body, &mut errs) {
        Ok(obj) => obj.and_then(|obj| bar_patch(&obj, &mut errs)),
        Err(resp) => return *resp,
    };
    match (ctx, id, patch) {
        (Some(ctx), Some(id), Some(patch)) if errs.is_empty() => {
            match svc.patch_bar(&ctx, id, expected, patch).await {
                Ok(bar) => bar_reply(&bar),
                Err(err) => problem(&err, &trace),
            }
        }
        _ => invalid(errs, &trace),
    }
}

/// `{bar_no?: string, weight?: Qty}`; other keys are ignored (paths/stock.yaml patchBar).
fn bar_patch(obj: &Map<String, Value>, errs: &mut Vec<FieldErr>) -> Option<BarPatch> {
    let before = errs.len();
    let mut patch = BarPatch::default();
    patch.bar_no = match obj.get("bar_no") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => {
            errs.push(FieldErr::new("bar_no", "type"));
            None
        }
        None => None,
    };
    patch.weight = match obj.get("weight") {
        Some(Value::Object(qty)) => unit_qty(qty, "weight", errs),
        Some(_) => {
            errs.push(FieldErr::new("weight", "type"));
            None
        }
        None => None,
    };
    (errs.len() == before).then_some(patch)
}

/// 200 `{id, version, bar_no, weight: Qty}` with `ETag: <version>`
/// (fixtures patchBar/response.json).
fn bar_reply(bar: &Bar) -> Response {
    let body = json!({
        "id": bar.id.get(),
        "version": bar.version.get(),
        "bar_no": bar.bar_no,
        "weight": {
            "value": bar.weight.value.e4().to_string(),
            "unit_code": bar.weight.unit_code,
        },
    });
    (
        [(header::ETAG, HeaderValue::from(bar.version.get()))],
        Json(body),
    )
        .into_response()
}

/// `trade_id`: a required integer of at least 1 (paths/stock.yaml createReceipt).
fn trade_id(obj: &Map<String, Value>, errs: &mut Vec<FieldErr>) -> Option<TradeId> {
    match obj.get("trade_id") {
        Some(Value::Number(n)) => match n.as_i64() {
            Some(id) if id >= 1 => Some(TradeId::new(id)),
            Some(_) => {
                errs.push(FieldErr::new("trade_id", "minimum"));
                None
            }
            None => {
                errs.push(FieldErr::new("trade_id", "type"));
                None
            }
        },
        Some(_) => {
            errs.push(FieldErr::new("trade_id", "type"));
            None
        }
        None => {
            errs.push(FieldErr::new("trade_id", "required"));
            None
        }
    }
}

/// Parses one `bars[i]` item at `bars[i]`.
type BarParser = fn(&Value, &str, &mut Vec<FieldErr>) -> Option<BarIn>;

/// `bars`: at least one item, each read by `parse`, in request order (paths/stock.yaml).
fn bars(
    obj: &Map<String, Value>,
    parse: BarParser,
    errs: &mut Vec<FieldErr>,
) -> Option<Vec<BarIn>> {
    let items = match obj.get("bars") {
        Some(Value::Array(items)) => items,
        Some(_) => {
            errs.push(FieldErr::new("bars", "type"));
            return None;
        }
        None => {
            errs.push(FieldErr::new("bars", "required"));
            return None;
        }
    };
    if items.is_empty() {
        errs.push(FieldErr::new("bars", "minItems"));
        return None;
    }
    let before = errs.len();
    let bars: Vec<BarIn> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| parse(item, &format!("bars[{i}]"), errs))
        .collect();
    (errs.len() == before).then_some(bars)
}

/// `{bar_no, weight: Qty}` (paths/stock.yaml markBarSameDistinct); other keys are ignored.
fn bar(item: &Value, at: &str, errs: &mut Vec<FieldErr>) -> Option<BarIn> {
    let Value::Object(obj) = item else {
        errs.push(FieldErr::new(at.to_owned(), "type"));
        return None;
    };
    let bar_no = string(obj, "bar_no", at, errs);
    let weight = qty_field(obj, "weight", at, errs);
    Some(BarIn::new(bar_no?, weight?))
}

/// `{bar_no, weight: Qty, brand, declared_weight: Qty}` (paths/stock.yaml createReceipt).
fn receipt_bar(item: &Value, at: &str, errs: &mut Vec<FieldErr>) -> Option<BarIn> {
    let base = bar(item, at, errs);
    let Value::Object(obj) = item else {
        return None;
    };
    let brand = string(obj, "brand", at, errs);
    let declared = qty_field(obj, "declared_weight", at, errs);
    let mut bar = base?;
    bar.brand = Some(brand?);
    bar.declared_weight = Some(declared?);
    Some(bar)
}

/// A required `Qty` field at `<at>.<key>`.
fn qty_field(
    obj: &Map<String, Value>,
    key: &str,
    at: &str,
    errs: &mut Vec<FieldErr>,
) -> Option<UnitQty> {
    match obj.get(key) {
        Some(Value::Object(qty)) => unit_qty(qty, &format!("{at}.{key}"), errs),
        Some(_) => {
            errs.push(FieldErr::new(format!("{at}.{key}"), "type"));
            None
        }
        None => {
            errs.push(FieldErr::new(format!("{at}.{key}"), "required"));
            None
        }
    }
}

/// `Qty`: `value` matches `^-?[0-9]{1,19}$` and fits i64 (core-v1.yaml `Qty`).
fn unit_qty(obj: &Map<String, Value>, at: &str, errs: &mut Vec<FieldErr>) -> Option<UnitQty> {
    let value = string(obj, "value", at, errs).and_then(|raw| {
        let parsed = qty_e4(&raw);
        if parsed.is_none() {
            errs.push(FieldErr::new(format!("{at}.value"), "pattern"));
        }
        parsed
    });
    let unit_code = string(obj, "unit_code", at, errs);
    Some(UnitQty::new(Qty::from_e4(value?), unit_code?))
}

fn qty_e4(raw: &str) -> Option<i64> {
    let digits = raw.strip_prefix('-').unwrap_or(raw);
    let shaped = (1..=19).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    if shaped {
        raw.parse::<i64>().ok()
    } else {
        None
    }
}

/// A required string field at `<at>.<key>`.
fn string(
    obj: &Map<String, Value>,
    key: &str,
    at: &str,
    errs: &mut Vec<FieldErr>,
) -> Option<String> {
    match obj.get(key) {
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => {
            errs.push(FieldErr::new(format!("{at}.{key}"), "type"));
            None
        }
        None => {
            errs.push(FieldErr::new(format!("{at}.{key}"), "required"));
            None
        }
    }
}

/// `WriteCtx` from `X-Source`, `X-Actor` and `X-Msg-Id`; also checks `Idempotency-Key`.
/// A missing `X-Actor` is `ui` for `X-Source: ui` and an error for `wa`.
pub(crate) fn write_ctx(headers: &HeaderMap, errs: &mut Vec<FieldErr>) -> Option<WriteCtx> {
    if header_text(headers, "Idempotency-Key", errs).is_none_or(str::is_empty) {
        required_once(errs, "Idempotency-Key");
    }
    let source = match header_text(headers, "X-Source", errs) {
        Some("wa") => Some(Source::Wa),
        Some("ui") => Some(Source::Ui),
        Some("") | None => {
            required_once(errs, "X-Source");
            None
        }
        Some(_) => {
            errs.push(FieldErr::new("header.X-Source", "enum"));
            None
        }
    };
    let actor = header_text(headers, "X-Actor", errs).filter(|a| !a.is_empty());
    let msg_id = header_text(headers, "X-Msg-Id", errs).map(str::to_owned);
    let actor = match (actor, source?) {
        (Some(actor), _) => actor,
        (None, Source::Ui) => "ui",
        (None, _) => {
            required_once(errs, "X-Actor");
            return None;
        }
    };
    let mut ctx = WriteCtx::new(source?, actor);
    ctx.msg_id = msg_id;
    Some(ctx)
}

/// Adds `header.<name>` `required` unless that header already failed (e.g. not UTF-8).
fn required_once(errs: &mut Vec<FieldErr>, name: &str) {
    let path = format!("header.{name}");
    if !errs.iter().any(|e| e.path == path) {
        errs.push(FieldErr::new(path, "required"));
    }
}

/// A header as text; a value that is not valid UTF-8 is a `type` error.
fn header_text<'a>(
    headers: &'a HeaderMap,
    name: &str,
    errs: &mut Vec<FieldErr>,
) -> Option<&'a str> {
    let value = headers.get(name)?;
    match std::str::from_utf8(value.as_bytes()) {
        Ok(text) => Some(text),
        Err(_) => {
            errs.push(FieldErr::new(format!("header.{name}"), "type"));
            None
        }
    }
}

/// The request's `Idempotency-Key`, used as the problem `trace_id`.
pub(crate) fn trace_id(headers: &HeaderMap) -> String {
    headers
        .get("Idempotency-Key")
        .and_then(|v| std::str::from_utf8(v.as_bytes()).ok())
        .unwrap_or_default()
        .to_owned()
}

/// The body as a JSON object. A body over the limit is answered at once with 413; a
/// non-JSON `Content-Type`, bad JSON or a non-object is a field error and `Ok(None)`.
pub(crate) fn json_object(
    headers: &HeaderMap,
    body: Result<Bytes, BytesRejection>,
    errs: &mut Vec<FieldErr>,
) -> Result<Option<Map<String, Value>>, Box<Response>> {
    let bytes = match body {
        Ok(bytes) => bytes,
        Err(rej) if rej.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            return Err(Box::new(too_large(&trace_id(headers))));
        }
        Err(_) => {
            errs.push(FieldErr::new("body", "read"));
            return Ok(None);
        }
    };
    if let Some(ct) = headers.get(header::CONTENT_TYPE)
        && !is_json(ct)
    {
        errs.push(FieldErr::new("header.Content-Type", "enum"));
        return Ok(None);
    }
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(obj)) => Ok(Some(obj)),
        Ok(_) => {
            errs.push(FieldErr::new("body", "type"));
            Ok(None)
        }
        Err(_) => {
            errs.push(FieldErr::new("body", "json"));
            Ok(None)
        }
    }
}

/// `application/json` or `application/<x>+json`, with any parameters.
fn is_json(ct: &HeaderValue) -> bool {
    let Ok(text) = ct.to_str() else {
        return false;
    };
    let mime = text
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    mime == "application/json" || (mime.starts_with("application/") && mime.ends_with("+json"))
}

/// 413 `PAYLOAD_TOO_LARGE` (errors.toml 1004).
pub(crate) fn too_large(trace: &str) -> Response {
    problem(
        &Error::new(PortCode::PayloadTooLarge, "request body is too large"),
        trace,
    )
}

/// 422 `VALIDATION` listing each failed header, path or body field.
pub(crate) fn invalid(errs: Vec<FieldErr>, trace: &str) -> Response {
    let mut err = Error::new(PortCode::Validation, "request failed validation");
    err.fields.extend(errs);
    problem(&err, trace)
}

/// problem+json for `err`. The status is the generated `ErrorCode::http()` of the same number;
/// a code with no HTTP status, or no generated code, is 500 `INTERNAL`.
pub(crate) fn problem(err: &Error, trace: &str) -> Response {
    let (code, status, wire) = ErrorCode::ALL
        .iter()
        .copied()
        .find(|code| *code as u16 == err.code.num())
        .and_then(|code| {
            let status = StatusCode::from_u16(code.http()?).ok()?;
            Some((code, status, problem_code(code)?))
        })
        .unwrap_or((
            ErrorCode::INTERNAL,
            StatusCode::INTERNAL_SERVER_ERROR,
            ProblemCode::Internal,
        ));
    let fields: Vec<ProblemFieldsItem> = err
        .fields
        .iter()
        .map(|f| ProblemFieldsItem {
            path: f.path.to_string(),
            rule: f.rule.to_string(),
        })
        .collect();
    let body = Problem {
        r#type: format!("urn:toolaah:err:{}", code.code()),
        title: code.code().to_owned(),
        status: i64::from(status.as_u16()),
        code: wire,
        code_num: i64::from(code as u16),
        detail: Some(err.detail.to_string()),
        fields: (!fields.is_empty()).then_some(fields),
        ask_id: err.ask_id.map(|id| id.get().to_string()),
        retry_after_ms: None,
        trace_id: trace.to_owned(),
    };
    (
        status,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        )],
        Json(body),
    )
        .into_response()
}

/// The wire `ProblemCode` of a generated code, matched by its string.
fn problem_code(code: ErrorCode) -> Option<ProblemCode> {
    serde_json::from_value(Value::String(code.code().to_owned())).ok()
}
