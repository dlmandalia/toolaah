//! M25 document file route (U1.62): `GET /docs/{id}/v/{n}/file` of
//! `contracts/openapi/paths/docs.yaml`, over the M14 `DocStore::file` port. The bytes go out
//! unchanged with `ETag` set to their lowercase hex sha256. A bad `id` or `n` is a 422 / 1001
//! problem body answered before the port is called; problem bodies come from `do.rs`.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::fmt::Write as _;
use std::sync::Arc;

use axum::Router;
use axum::extract::rejection::PathRejection;
use axum::extract::{FromRef, Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use sha2::{Digest, Sha256};
use toolaah_ports::{DocStore, Error, ErrorCode, FieldErr};
use toolaah_types::DocId;

use super::r#do::{invalid, path_i64, problem};

/// Routes relative to the `/v1` base (paths/docs.yaml).
pub fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    Arc<dyn DocStore>: FromRef<S>,
{
    Router::new().route("/docs/{id}/v/{n}/file", get(get_doc_file))
}

async fn get_doc_file(
    State(store): State<Arc<dyn DocStore>>,
    path: Result<Path<(String, String)>, PathRejection>,
) -> Response {
    let (raw_id, raw_n) = match path {
        Ok(Path((id, n))) => (Some(id), Some(n)),
        Err(_) => (None, None),
    };
    let mut errs = Vec::new();
    let id = path_i64(raw_id.as_deref(), "id", &mut errs).map(DocId::new);
    let n = path_i64(raw_n.as_deref(), "n", &mut errs).and_then(|n| version(n, &mut errs));
    let (Some(id), Some(n)) = (id, n) else {
        return invalid(errs, "");
    };
    let bytes = match store.file(id, n).await {
        Ok(bytes) => bytes,
        Err(err) => return problem(&err, ""),
    };
    let Ok(etag) = HeaderValue::try_from(sha256_hex(&bytes)) else {
        return problem(&Error::new(ErrorCode::Internal, "etag is not a header"), "");
    };
    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            ),
            (header::ETAG, etag),
        ],
        bytes,
    )
        .into_response()
}

/// `n` as the port's `i32` version: 1 to `i32::MAX`.
fn version(n: i64, errs: &mut Vec<FieldErr>) -> Option<i32> {
    if n < 1 {
        errs.push(FieldErr::new("path.n", "minimum"));
        return None;
    }
    let ver = i32::try_from(n).ok();
    if ver.is_none() {
        errs.push(FieldErr::new("path.n", "maximum"));
    }
    ver
}

/// Lowercase hex sha256, 64 characters (paths/docs.yaml `ETag` pattern `^[0-9a-f]{64}$`).
fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}
