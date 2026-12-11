//! M29 `POST /v1/extract` (contracts/openapi/paths/extract.yaml; 04-lld/00-contracts-api §3).
//!
//! [`router`] checks the body, maps it to one [`ExtractRequest`] with the chain in the
//! order sent (FR-13), calls the injected [`AiAdapter`] once and writes the
//! `ExtractResponse` as the 200 body. Bodies over 512 KB (04-lld/00-contracts-api §1)
//! give 413 `PAYLOAD_TOO_LARGE`; bad bodies give 422 `VALIDATION` with `fields[]`;
//! neither calls the port. A port `Err` is written as problem+json with the HTTP
//! status of its code (04-lld/00-error-codes §1, §2); codes with no HTTP status
//! (`AI_EXHAUSTED`) or not in the table give 500 `INTERNAL`.
//!
//! `GET /healthz` (NFR-21, CR-053) answers 200 `{"status":"ok"}` with no auth; it
//! never calls the port and takes no permit.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod problem;
mod wire;

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use serde_json::json;
use toolaah_ports::{AiAdapter, Error, ErrorCode, ExtractRequest, FieldErr};

/// Body cap for `/v1/extract`, 512 KB (04-lld/00-contracts-api §1).
const BODY_LIMIT: usize = 524_288;

/// The `/v1/extract` and `/healthz` router over one `AiAdapter` port.
pub fn router(port: Arc<dyn AiAdapter>) -> Router {
    Router::new()
        .route("/v1/extract", post(extract))
        .route("/healthz", get(healthz))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .with_state(port)
}

async fn healthz() -> Response {
    wire::json(StatusCode::OK, "application/json", &json!({"status": "ok"}))
}

async fn extract(
    State(port): State<Arc<dyn AiAdapter>>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let body = match body {
        Ok(body) => body,
        Err(rej) if rej.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            return problem::write(&Error::new(ErrorCode::PayloadTooLarge, "body over 512 KB"));
        }
        Err(_) => return problem::write(&invalid("body", "readable")),
    };
    let req: ExtractRequest = match wire::request(&body) {
        Ok(req) => req,
        Err(fields) => {
            let mut err = Error::new(ErrorCode::Validation, "request body fails extract.yaml");
            err.fields.extend(fields);
            return problem::write(&err);
        }
    };
    match port.extract(req).await {
        Ok(resp) => match wire::response(&resp) {
            Some(body) => wire::json(StatusCode::OK, "application/json", &body),
            None => problem::write(&Error::new(
                ErrorCode::Internal,
                "port returned an unwritable response",
            )),
        },
        Err(err) => problem::write(&err),
    }
}

fn invalid(path: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, "request body fails extract.yaml");
    err.fields.push(FieldErr::new(path, rule));
    err
}
