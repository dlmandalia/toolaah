//! Port `Error` to RFC 9457 problem+json (04-lld/00-error-codes.md §1, contracts/errors.toml).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::atomic::{AtomicU64, Ordering};

use axum::Json;
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use toolaah_ports::Error;

use crate::r#gen::error_code::ErrorCode;

/// Back-off hint on codes marked `retry_after_ms = true` in errors.toml (spec assumption: fixed).
const RETRY_AFTER_MS: u64 = 100;

/// Per-process request counter rendered as the problem `trace_id`.
static TRACE: AtomicU64 = AtomicU64::new(1);

/// A port error on its way out as problem+json; handlers return `Result<_, Problem>`.
#[derive(Debug)]
pub struct Problem(pub Box<Error>);

impl From<Error> for Problem {
    fn from(err: Error) -> Problem {
        Problem(Box::new(err))
    }
}

/// The generated code with this number and an HTTP status; anything else is `INTERNAL`.
fn wire_code(num: u16) -> (ErrorCode, u16) {
    ErrorCode::ALL
        .iter()
        .find(|c| **c as u16 == num)
        .and_then(|c| c.http().map(|s| (*c, s)))
        .unwrap_or((ErrorCode::INTERNAL, 500))
}

/// Codes whose problem body carries `retry_after_ms` (errors.toml `retry_after_ms = true`).
fn has_retry_after(code: ErrorCode) -> bool {
    matches!(code, ErrorCode::QUORUM_LOST | ErrorCode::BUSY)
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let err = self.0;
        let (code, status) = wire_code(err.code.num());
        let fields: Vec<Value> = err
            .fields
            .iter()
            .map(|f| json!({"path": f.path, "rule": f.rule}))
            .collect();
        let mut body = Map::new();
        body.insert(
            "type".into(),
            format!("urn:toolaah:err:{}", code.code()).into(),
        );
        body.insert("title".into(), code.code().into());
        body.insert("status".into(), status.into());
        body.insert("code".into(), code.code().into());
        body.insert("code_num".into(), (code as u16).into());
        body.insert("detail".into(), err.detail.as_ref().into());
        body.insert("fields".into(), fields.into());
        if let Some(ask) = err.ask_id {
            body.insert("ask_id".into(), ask.get().to_string().into());
        }
        if has_retry_after(code) {
            body.insert("retry_after_ms".into(), RETRY_AFTER_MS.into());
        }
        let trace = TRACE.fetch_add(1, Ordering::Relaxed);
        body.insert("trace_id".into(), trace.to_string().into());

        let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let mut res = (status, Json(Value::Object(body))).into_response();
        res.headers_mut().insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        res
    }
}
