//! M25 ask route: `POST /asks/{id}/answer` (contracts/openapi/paths/asks.yaml; FR-5, NFR-17).
//!
//! Any WA-group member may answer (FR-5): `X-Actor` is forwarded as the audited answerer with no
//! check on who it is. The bridge bearer is needed when `X-Source: wa`. One `Asks::answer` call
//! per request; idempotency (NFR-17 replay, 202 in progress) belongs to the layer in front.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{FromRef, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use toolaah_ports::{Asks, Source, WriteCtx};
use toolaah_types::AskId;

use super::wa::{
    BridgeAuth, Reject, has_bearer, internal, invalid, json_object, optional_header, path_id,
    port_problem, require_bearer, require_header,
};

/// State for the ask route.
#[derive(Clone)]
pub struct AsksState {
    asks: Arc<dyn Asks>,
    auth: Arc<dyn BridgeAuth>,
}

impl AsksState {
    /// Builds the state from the M20 port and the bearer check.
    pub fn new(asks: Arc<dyn Asks>, auth: Arc<dyn BridgeAuth>) -> AsksState {
        AsksState { asks, auth }
    }
}

/// `/asks/{id}/answer`, relative to `/v1`.
pub fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    AsksState: FromRef<S>,
{
    Router::new().route("/asks/{id}/answer", post(answer))
}

async fn answer(
    State(st): State<AsksState>,
    headers: HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    answer_inner(&st, &headers, id, body)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn answer_inner(
    st: &AsksState,
    headers: &HeaderMap,
    id: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, Reject> {
    let from_wa = headers.get("X-Source").is_some_and(|v| v == "wa");
    if from_wa || has_bearer(headers) {
        require_bearer(headers, st.auth.as_ref())?;
    }
    require_header(headers, "Idempotency-Key")?;
    let source = match require_header(headers, "X-Source")? {
        "wa" => Source::Wa,
        "ui" => Source::Ui,
        _ => return Err(invalid("X-Source", "enum")),
    };
    let actor = match (optional_header(headers, "X-Actor")?, source) {
        (Some(actor), _) => actor,
        (None, Source::Ui) => "ui",
        (None, _) => return Err(invalid("X-Actor", "required")),
    };
    let mut ctx = WriteCtx::new(source, actor);
    ctx.msg_id = optional_header(headers, "X-Msg-Id")?.map(str::to_owned);
    let id = AskId::new(path_id(id)?);
    let obj = json_object(body)?;
    let answer = match obj.get("answer") {
        Some(v) if v.is_object() => v,
        Some(_) => return Err(invalid("answer", "type")),
        None => return Err(invalid("answer", "required")),
    };
    let answer = serde_json::to_string(answer).map_err(|_| internal("answer encode"))?;
    st.asks
        .answer(&ctx, id, answer)
        .await
        .map_err(|e| port_problem(&e))?;
    Ok(StatusCode::OK.into_response())
}
