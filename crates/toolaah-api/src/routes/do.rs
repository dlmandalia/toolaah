//! M25 delivery order routes (U1.62): `POST /dos` and `POST /dos/{id}/approve` of
//! `contracts/openapi/paths/do.yaml`, over the M16 `DoService` port (FR-25). `POST /dos` runs
//! `checks` first and calls `pack` only when they pass, so a blocked DO creates nothing
//! (AT-FR-25-a). `pack` re-runs the same checks under the trade lock (CR-094), so a `BLOCKED_DO`
//! from `pack` is answered exactly like one from `checks`. Every request error is a 422 / 1001 problem body answered before any port call,
//! and nothing is called after a port `Err`. A `checks` warning never blocks: after a successful
//! `pack` the 201 body gains `warning` and one stderr line is written (CR-087). A `rate_missing`
//! warning has no allotted amount, so its body and line leave out `allotted_paise` (CR-107).
//! The problem-body helpers here are shared with `docs.rs`. Every error in the optional `collector` and
//! `authority_letter` objects (CR-086) is at path `collector` and never carries Aadhaar digits.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{FromRef, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Map, Value, json};
use toolaah_ports::{
    AadhaarLast4, AuthorityLetter, Collector, DoCreate, DoService, DoWarning, DocRef, Error,
    FieldErr, Source, WriteCtx,
};
use toolaah_types::{DocId, TradeId, VaultId};

use crate::r#gen::error_code::ErrorCode;
use crate::r#gen::openapi::{Problem, ProblemCode, ProblemFieldsItem};

/// Routes relative to the `/v1` base (paths/do.yaml).
pub fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    Arc<dyn DoService>: FromRef<S>,
{
    Router::new()
        .route("/dos", post(create_do))
        .route("/dos/{id}/approve", post(approve_do))
}

async fn create_do(
    State(svc): State<Arc<dyn DoService>>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let trace = trace_id(&headers);
    let mut errs = Vec::new();
    let ctx = write_ctx(&headers, &mut errs);
    json_type(&headers, &mut errs);
    let create = do_create(body, &mut errs);
    let (Some(ctx), Some(create)) = (ctx, create) else {
        return invalid(errs, trace);
    };
    if !errs.is_empty() {
        return invalid(errs, trace);
    }
    let warning = match svc.checks(&create).await {
        Ok(warning) => warning,
        Err(err) => return problem(&err, trace),
    };
    let packed = svc.pack(&ctx, create).await;
    match (packed, warning) {
        (Ok(doc), Some(warning)) => {
            eprintln!("{}", warning_log_line(doc.id, &warning));
            let etag = HeaderValue::from(doc.version.get());
            let mut warning_body = Map::new();
            warning_body.insert("name".into(), json!(warning.name));
            warning_body.insert(
                "invoice_net_paise".into(),
                json!(warning.invoice_net.paise()),
            );
            if let Some(allotted) = warning.allotted {
                warning_body.insert("allotted_paise".into(), json!(allotted.paise()));
            }
            let body = json!({
                "id": doc.id.get(),
                "version": doc.version.get(),
                "warning": warning_body,
            });
            (StatusCode::CREATED, [(header::ETAG, etag)], Json(body)).into_response()
        }
        (packed, _) => reply(packed, StatusCode::CREATED, trace),
    }
}

/// The one stderr line for a DO packed with a `checks` warning: the DO id and the paise amounts
/// only (CR-087); `allotted_paise=` only when the allotted amount is known (CR-107).
pub fn warning_log_line(id: DocId, warning: &DoWarning) -> String {
    let line = format!(
        "toolaah-api: DO {} warning {} invoice_net_paise={}",
        id.get(),
        warning.name,
        warning.invoice_net.paise()
    );
    match warning.allotted {
        Some(allotted) => format!("{line} allotted_paise={}", allotted.paise()),
        None => line,
    }
}

/// The contract defines no body, so any body sent is not read.
async fn approve_do(
    State(svc): State<Arc<dyn DoService>>,
    headers: HeaderMap,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let trace = trace_id(&headers);
    let mut errs = Vec::new();
    let ctx = write_ctx(&headers, &mut errs);
    let raw = path.ok().map(|Path(raw)| raw);
    let id = path_i64(raw.as_deref(), "id", &mut errs).map(DocId::new);
    match (ctx, id) {
        (Some(ctx), Some(id)) if errs.is_empty() => {
            reply(svc.approve(&ctx, id).await, StatusCode::OK, trace)
        }
        _ => invalid(errs, trace),
    }
}

/// `{id, version}` with `ETag: <version>`, or the port error as problem+json.
fn reply(result: Result<DocRef, Error>, status: StatusCode, trace: &str) -> Response {
    match result {
        Ok(doc) => {
            let etag = HeaderValue::from(doc.version.get());
            let body = json!({"id": doc.id.get(), "version": doc.version.get()});
            (status, [(header::ETAG, etag)], Json(body)).into_response()
        }
        Err(err) => problem(&err, trace),
    }
}

/// `WriteCtx` from `X-Source`, `X-Actor` and `X-Msg-Id`; also checks `Idempotency-Key`.
fn write_ctx(headers: &HeaderMap, errs: &mut Vec<FieldErr>) -> Option<WriteCtx> {
    required_text(headers, "Idempotency-Key", errs);
    let source = match required_text(headers, "X-Source", errs) {
        Some("wa") => Some(Source::Wa),
        Some("ui") => Some(Source::Ui),
        Some(_) => {
            errs.push(FieldErr::new("header.X-Source", "enum"));
            None
        }
        None => None,
    };
    let before = errs.len();
    let actor = text(headers, "X-Actor", errs);
    let actor_bad = errs.len() > before;
    let msg_id = text(headers, "X-Msg-Id", errs).map(str::to_owned);
    let source = source?;
    let actor = match actor {
        Some(actor) => actor.to_owned(),
        None if source == Source::Ui => "ui".to_owned(),
        None => {
            if !actor_bad {
                errs.push(FieldErr::new("header.X-Actor", "required"));
            }
            return None;
        }
    };
    let mut ctx = WriteCtx::new(source, actor);
    ctx.msg_id = msg_id;
    Some(ctx)
}

/// A header as UTF-8 text; empty counts as absent, and a value that is not UTF-8 is a `type`
/// error at `header.<name>`.
fn text<'a>(
    headers: &'a HeaderMap,
    name: &'static str,
    errs: &mut Vec<FieldErr>,
) -> Option<&'a str> {
    let value = headers.get(name)?;
    match std::str::from_utf8(value.as_bytes()) {
        Ok("") => None,
        Ok(text) => Some(text),
        Err(_) => {
            errs.push(FieldErr::new(format!("header.{name}"), "type"));
            None
        }
    }
}

/// A header that must be present and non-empty; absent is a `required` error.
fn required_text<'a>(
    headers: &'a HeaderMap,
    name: &'static str,
    errs: &mut Vec<FieldErr>,
) -> Option<&'a str> {
    let before = errs.len();
    let value = text(headers, name, errs);
    if value.is_none() && errs.len() == before {
        errs.push(FieldErr::new(format!("header.{name}"), "required"));
    }
    value
}

/// `Content-Type` must be `application/json`, with or without parameters.
fn json_type(headers: &HeaderMap, errs: &mut Vec<FieldErr>) {
    let Some(value) = required_text(headers, "Content-Type", errs) else {
        return;
    };
    let essence = value.split(';').next().unwrap_or_default().trim();
    if !essence.eq_ignore_ascii_case("application/json") {
        errs.push(FieldErr::new("header.Content-Type", "media_type"));
    }
}

/// The body as `DoCreate`: `trade_ids` (int64, at least one) and `vault_id` (int64), both required,
/// and the optional `collector` and `authority_letter` objects (CR-086).
fn do_create(body: Result<Bytes, BytesRejection>, errs: &mut Vec<FieldErr>) -> Option<DoCreate> {
    let obj = match body.ok().map(|b| serde_json::from_slice::<Value>(&b)) {
        Some(Ok(Value::Object(obj))) => obj,
        Some(Ok(_)) => {
            errs.push(FieldErr::new("body", "object"));
            return None;
        }
        _ => {
            errs.push(FieldErr::new("body", "json"));
            return None;
        }
    };
    let trade_ids = trade_ids(&obj, errs);
    let vault_id = match obj.get("vault_id") {
        None => {
            errs.push(FieldErr::new("vault_id", "required"));
            None
        }
        Some(value) => {
            let id = value.as_i64();
            if id.is_none() {
                errs.push(FieldErr::new("vault_id", "type"));
            }
            id
        }
    };
    let collector = collector(&obj, errs);
    let letter = authority_letter(&obj, errs);
    Some(DoCreate::new(trade_ids?, VaultId::new(vault_id?)).with_collector(collector?, letter?))
}

/// `collector: {name, aadhaar_last4}`; absent or `null` is `Some(None)`, an error is `None`.
fn collector(obj: &Map<String, Value>, errs: &mut Vec<FieldErr>) -> Option<Option<Collector>> {
    let Some(fields) = optional_object(obj, "collector", errs)? else {
        return Some(None);
    };
    let name = collector_text(fields, "name", errs);
    let last4 = aadhaar_last4(fields, errs);
    Some(Some(Collector::new(name?, last4?)))
}

/// `authority_letter: {collector_name, aadhaar_last4, letter_ref}`; absent or `null` is
/// `Some(None)`, an error is `None`.
fn authority_letter(
    obj: &Map<String, Value>,
    errs: &mut Vec<FieldErr>,
) -> Option<Option<AuthorityLetter>> {
    let Some(fields) = optional_object(obj, "authority_letter", errs)? else {
        return Some(None);
    };
    let name = collector_text(fields, "collector_name", errs);
    let last4 = aadhaar_last4(fields, errs);
    let letter_ref = collector_text(fields, "letter_ref", errs);
    Some(Some(AuthorityLetter::new(name?, last4?, letter_ref?)))
}

/// An optional object at `key`: absent or `null` is `Some(None)`; anything but an object is a
/// `type` error at `collector`.
fn optional_object<'a>(
    obj: &'a Map<String, Value>,
    key: &str,
    errs: &mut Vec<FieldErr>,
) -> Option<Option<&'a Map<String, Value>>> {
    match obj.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(Value::Object(fields)) => Some(Some(fields)),
        Some(_) => {
            errs.push(FieldErr::new("collector", "type"));
            None
        }
    }
}

/// A collector text field: not a string is `type`, missing or blank is `required`, both at
/// `collector`. The value is kept as sent.
fn collector_text(
    fields: &Map<String, Value>,
    key: &str,
    errs: &mut Vec<FieldErr>,
) -> Option<String> {
    match fields.get(key) {
        Some(Value::String(text)) if !text.trim().is_empty() => Some(text.clone()),
        None | Some(Value::String(_)) => {
            errs.push(FieldErr::new("collector", "required"));
            None
        }
        Some(_) => {
            errs.push(FieldErr::new("collector", "type"));
            None
        }
    }
}

/// `aadhaar_last4` through `AadhaarLast4::parse`; not a string is the same `aadhaar_last4_format`
/// error. No error carries the value.
fn aadhaar_last4(fields: &Map<String, Value>, errs: &mut Vec<FieldErr>) -> Option<AadhaarLast4> {
    let parsed = AadhaarLast4::parse(
        fields
            .get("aadhaar_last4")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    );
    match parsed {
        Ok(last4) => Some(last4),
        Err(err) => {
            errs.extend(err.fields);
            None
        }
    }
}

fn trade_ids(obj: &Map<String, Value>, errs: &mut Vec<FieldErr>) -> Option<Vec<TradeId>> {
    let items = match obj.get("trade_ids") {
        None => {
            errs.push(FieldErr::new("trade_ids", "required"));
            return None;
        }
        Some(Value::Array(items)) => items,
        Some(_) => {
            errs.push(FieldErr::new("trade_ids", "type"));
            return None;
        }
    };
    if items.is_empty() {
        errs.push(FieldErr::new("trade_ids", "minItems"));
        return None;
    }
    let before = errs.len();
    let ids: Vec<TradeId> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let id = item.as_i64().map(TradeId::new);
            if id.is_none() {
                errs.push(FieldErr::new(format!("trade_ids[{i}]"), "type"));
            }
            id
        })
        .collect();
    (errs.len() == before).then_some(ids)
}

/// A path param as int64; anything else is a `type` error at `path.<name>`.
pub(crate) fn path_i64(
    raw: Option<&str>,
    name: &'static str,
    errs: &mut Vec<FieldErr>,
) -> Option<i64> {
    let value = raw.and_then(|raw| raw.parse::<i64>().ok());
    if value.is_none() {
        errs.push(FieldErr::new(format!("path.{name}"), "type"));
    }
    value
}

/// The `Idempotency-Key` as text, used as the problem `trace_id`; empty when absent.
fn trace_id(headers: &HeaderMap) -> &str {
    headers
        .get("Idempotency-Key")
        .and_then(|v| std::str::from_utf8(v.as_bytes()).ok())
        .unwrap_or_default()
}

/// 422 `VALIDATION` listing each failed header, path param or body field.
pub(crate) fn invalid(errs: Vec<FieldErr>, trace: &str) -> Response {
    let mut err = Error::new(
        toolaah_ports::ErrorCode::Validation,
        "request failed validation",
    );
    err.fields.extend(errs);
    problem(&err, trace)
}

/// problem+json for `err` (04-lld/00-error-codes §1). The status is the generated
/// `ErrorCode::http()` of the same number; a code with no HTTP status, or no generated code, is
/// 500 `INTERNAL`.
pub(crate) fn problem(err: &Error, trace: &str) -> Response {
    let (code, wire) = ErrorCode::ALL
        .iter()
        .copied()
        .find(|code| *code as u16 == err.code.num())
        .filter(|code| code.http().is_some())
        .and_then(|code| Some((code, wire_code(code)?)))
        .unwrap_or((ErrorCode::INTERNAL, ProblemCode::Internal));
    let status = code
        .http()
        .and_then(|s| StatusCode::from_u16(s).ok())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let fields: Vec<ProblemFieldsItem> = err
        .fields
        .iter()
        .map(|f| ProblemFieldsItem {
            path: f.path.to_string(),
            rule: f.rule.to_string(),
        })
        .collect();
    let body = Problem {
        ask_id: err.ask_id.map(|id| id.get().to_string()),
        code: wire,
        code_num: i64::from(code as u16),
        detail: Some(err.detail.to_string()),
        fields: (!fields.is_empty()).then_some(fields),
        retry_after_ms: None,
        status: i64::from(status.as_u16()),
        title: code.code().to_owned(),
        trace_id: trace.to_owned(),
        r#type: format!("urn:toolaah:err:{}", code.code()),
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

fn wire_code(code: ErrorCode) -> Option<ProblemCode> {
    serde_json::from_value(Value::String(code.code().to_owned())).ok()
}
