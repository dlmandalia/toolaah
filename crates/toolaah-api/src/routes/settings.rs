//! M25 settings routes (U1.64): `GET`/`PATCH /settings/{key}` on the M04 `Settings` port, with
//! `ETag: <version>` and `If-Match` (04-lld/00-contracts-api.md §1, §4; paths/settings.yaml).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::header::{ETAG, IF_MATCH};
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};
use toolaah_ports::{Error, ErrorCode, FieldErr, Setting, Source, WriteCtx};
use toolaah_types::Version;

use crate::edge::{AppState, Problem};

/// The settings routes, mounted under `/v1` inside the edge stack.
pub fn routes() -> Router<AppState> {
    Router::new().route("/settings/{key}", get(read).patch(write))
}

/// `GET /settings/{key}`: the current version and value.
async fn read(State(state): State<AppState>, Path(key): Path<String>) -> Result<Response, Problem> {
    reply(state.settings.get(&key)?)
}

/// `PATCH /settings/{key}`: 428 without `If-Match`, 422 on bad headers or body, else one `set`.
async fn write(
    State(state): State<AppState>,
    Path(key): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Problem> {
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let Some(if_match) = headers.get(IF_MATCH) else {
        return Err(Error::new(ErrorCode::PreconditionRequired, "If-Match is required").into());
    };

    let mut fields = Vec::new();
    let expected = if_match
        .to_str()
        .ok()
        .and_then(|v| v.trim().parse::<i32>().ok());
    if expected.is_none() {
        fields.push(FieldErr::new("If-Match", "integer version"));
    }
    if header("idempotency-key").is_none_or(str::is_empty) {
        fields.push(FieldErr::new("Idempotency-Key", "required"));
    }
    let source = match header("x-source") {
        Some("wa") => Some(Source::Wa),
        Some("ui") => Some(Source::Ui),
        _ => None,
    };
    if source.is_none() {
        fields.push(FieldErr::new("X-Source", "one of wa|ui"));
    }
    let value = match serde_json::from_slice::<Value>(&body) {
        Ok(Value::Object(mut obj)) => obj.remove("value"),
        _ => None,
    };
    if value.is_none() {
        fields.push(FieldErr::new("value", "required"));
    }
    let (Some(expected), Some(source), Some(value), true) =
        (expected, source, value, fields.is_empty())
    else {
        let mut err = Error::new(ErrorCode::Validation, "invalid settings write");
        err.fields.extend(fields);
        return Err(err.into());
    };

    let mut ctx = WriteCtx::new(source, header("x-actor").unwrap_or("ui"));
    ctx.msg_id = header("x-msg-id").map(str::to_string);
    let saved = state
        .settings
        .set(&ctx, &key, Version::new(expected), value.to_string())
        .await?;
    reply(saved)
}

/// 200 `{key, version, value}` with `ETag: <version>`; a stored value that is not JSON is 500.
fn reply(setting: Setting) -> Result<Response, Problem> {
    let value: Value = serde_json::from_str(&setting.value)
        .map_err(|_| Error::new(ErrorCode::Internal, "stored setting is not JSON"))?;
    let version = setting.version.get();
    let body = json!({"key": setting.key, "version": version, "value": value});
    let mut res = Json(body).into_response();
    res.headers_mut().insert(ETAG, HeaderValue::from(version));
    Ok(res)
}
