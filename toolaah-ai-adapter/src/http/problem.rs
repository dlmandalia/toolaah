//! problem+json writer for `/v1/extract` errors (04-lld/00-error-codes §1, §2).

use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value, json};
use toolaah_ports::{Error, ErrorCode};

use super::wire;

/// Writes `err` as an RFC 9457 problem body with its code's HTTP status.
pub(super) fn write(err: &Error) -> Response {
    let (status, code) = match http_status(err.code) {
        Some(status) => (status, err.code),
        None => (StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::Internal),
    };
    let fields: Vec<Value> = err
        .fields
        .iter()
        .map(|f| json!({"path": f.path, "rule": f.rule}))
        .collect();
    let mut body = Map::new();
    body.insert(
        "type".into(),
        json!(format!("urn:toolaah:err:{}", code.as_str())),
    );
    body.insert("title".into(), json!(code.as_str()));
    body.insert("status".into(), json!(status.as_u16()));
    body.insert("code".into(), json!(code.as_str()));
    body.insert("code_num".into(), json!(code.num()));
    body.insert("detail".into(), json!(err.detail));
    body.insert("fields".into(), Value::Array(fields));
    if let Some(ask_id) = err.ask_id {
        body.insert("ask_id".into(), json!(ask_id.get()));
    }
    // Tracing is not wired in M29 yet; the Problem schema still requires the key.
    body.insert("trace_id".into(), json!(""));
    wire::json(status, "application/problem+json", &Value::Object(body))
}

/// HTTP status per code (04-lld/00-error-codes §2); `None` for codes with no HTTP status.
fn http_status(code: ErrorCode) -> Option<StatusCode> {
    let status = match code {
        ErrorCode::Validation => StatusCode::UNPROCESSABLE_ENTITY,
        ErrorCode::Ambiguous => StatusCode::UNPROCESSABLE_ENTITY,
        ErrorCode::NotFound => StatusCode::NOT_FOUND,
        ErrorCode::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        ErrorCode::Unauthorized => StatusCode::UNAUTHORIZED,
        ErrorCode::PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
        ErrorCode::VersionStale => StatusCode::CONFLICT,
        ErrorCode::DuplicateHeld => StatusCode::CONFLICT,
        ErrorCode::BarAllocated => StatusCode::CONFLICT,
        ErrorCode::WeightTolerance => StatusCode::UNPROCESSABLE_ENTITY,
        ErrorCode::ReleasedLocked => StatusCode::CONFLICT,
        ErrorCode::BlockedDo => StatusCode::UNPROCESSABLE_ENTITY,
        ErrorCode::SeriesConflict => StatusCode::CONFLICT,
        ErrorCode::ClaimLeaseLost => StatusCode::CONFLICT,
        ErrorCode::QuorumLost => StatusCode::SERVICE_UNAVAILABLE,
        ErrorCode::Deadline => StatusCode::GATEWAY_TIMEOUT,
        ErrorCode::Busy => StatusCode::SERVICE_UNAVAILABLE,
        ErrorCode::RetryExhausted => StatusCode::SERVICE_UNAVAILABLE,
        ErrorCode::Held => StatusCode::SERVICE_UNAVAILABLE,
        ErrorCode::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        // AI_EXHAUSTED never reaches HTTP; codes added after this table are bugs here.
        _ => return None,
    };
    Some(status)
}
