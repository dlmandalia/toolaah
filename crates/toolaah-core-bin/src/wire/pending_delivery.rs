//! ORDER: 65
//! Wires `GET /v1/reports/pending-delivery` (U2.54; 04-lld/10-delta-v053-api.md §1; FR-157).
//!
//! The route hands the raw query string, header map and body bytes to a [`PendingDeliverySeam`]
//! unchanged and maps its answer: success to `application/json`, an error to
//! `application/problem+json` with `code` and `code_num` (2026 400, 2027 403, 3007 503). It holds no
//! report logic. The seam impl over `toolaah_read::pending_delivery::PendingDelivery::http` needs a
//! `toolaah-read` dependency this unit does not own, and the router is not yet mounted in the app;
//! both are listed in evidence/U2.54/defects.md. No `wire` fn, so the U0.9 seed applies.

use std::future::Future;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::RawQuery;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::json;

/// The route path.
pub const PATH: &str = "/v1/reports/pending-delivery";

/// A failed report as problem+json fields (04-lld/00-error-codes-2.md).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingDeliveryError {
    /// HTTP status.
    pub status: u16,
    /// Problem `code`, e.g. `PENDING_DELIVERY_PARAM`.
    pub code: &'static str,
    /// Problem `code_num`, e.g. 2026.
    pub code_num: u16,
    /// Problem `detail`.
    pub detail: String,
    /// Problem `trace_id`.
    pub trace_id: String,
}

/// The report behind the route: raw request parts in, JSON body or error out.
pub trait PendingDeliverySeam: Send + Sync + 'static {
    /// The 200 JSON body for this request, or the error to send instead.
    fn report(
        &self,
        query: Option<String>,
        headers: HeaderMap,
        body: Bytes,
    ) -> impl Future<Output = Result<String, PendingDeliveryError>> + Send;
}

/// A router with only `GET` [`PATH`]; other methods are 405.
pub fn router<S: PendingDeliverySeam>(seam: Arc<S>) -> Router {
    Router::new().route(
        PATH,
        get(
            move |RawQuery(query): RawQuery, headers: HeaderMap, body: Bytes| async move {
                respond(seam.report(query, headers, body).await)
            },
        ),
    )
}

fn respond(result: Result<String, PendingDeliveryError>) -> Response {
    match result {
        Ok(body) => (
            StatusCode::OK,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )],
            body,
        )
            .into_response(),
        Err(e) => {
            let status =
                StatusCode::from_u16(e.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            let body = json!({
                "type": format!("urn:toolaah:err:{}", e.code),
                "title": e.code,
                "status": status.as_u16(),
                "code": e.code,
                "code_num": e.code_num,
                "detail": e.detail,
                "trace_id": e.trace_id,
            });
            (
                status,
                [(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/problem+json"),
                )],
                body.to_string(),
            )
                .into_response()
        }
    }
}
