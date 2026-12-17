//! ORDER: 54
//! Serves `PUT /v1/wa/media/{sha256}` (CR-177, D-657): the bridge pushes a WA file's raw bytes
//! here before it posts the inbound whose `media_ref` is that sha256, and core stores them as a
//! content-addressed asset (sql/0004 `asset` / `asset_chunk`, ADR-016). Checks, in order:
//! 1. `Authorization: Bearer <bridge token>` through `wire::contacts::authorize`, with the api's
//!    `bridge_auth` or one that refuses every bearer; a missing header is refused too. 401 / 1005,
//!    before the body is read.
//! 2. `{sha256}` is 64 lowercase hex characters, else 422 / 1001.
//! 3. No `PgDb` is `edge::unset_slot()` (503 / 3004).
//! 4. An asset that is already `COMPLETE` answers 200 `{"sha256"}` and writes nothing; the body is
//!    never read.
//! 5. The body is read up to `docstore::MAX_BYTES` (10 485 760): a larger declared or read length
//!    is 413 / 1004, an empty body 422 / 1001.
//! 6. The body's sha256 comes from Postgres `select sha256($1::bytea)` (core-bin has no hash
//!    crate); one that differs from the path is 422 / 1001 and nothing is written.
//! 7. At most `docstore::MAX_UPLOADS` (2) uploads write at once; a third is 503 / 3004 with
//!    `retry_after_ms`.
//! 8. `upsert_asset` (mime from `Content-Type`: PDF, xlsx, JPEG, PNG, else
//!    `application/octet-stream`), one `write_chunk` per 64 KB chunk with at least `CHUNK_GAP`
//!    between chunk commits on the state `Clock`, then `mark_complete`: 201 `{"sha256"}`. This is
//!    `DocStoreImpl::upload`'s loop over the public `Storage` methods (that loop is private).
//!
//! Storage is `toolaah_docs::pg::PgStorage` on the `PgDb` writes pool, as in `wire/docs.rs`.
//! Errors are problem+json through `toolaah-api`'s `Problem`. `app::router` mounts [`router`] at
//! [`PATHS`] **without** `edge::wrap`: its fixed 512 KB body cap would refuse files up to 10 MB,
//! so this route has its own bearer check, body cap and upload limit. It sets no slot, so there is
//! no `wire` fn. The route has no `contracts/openapi` entry yet (evidence/CR-177/defects.md).

use std::future::poll_fn;
use std::pin::Pin;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::put;
use hyper::body::Body as _;
use serde_json::json;
use tokio::sync::Semaphore;
use toolaah_api::edge::Problem;
use toolaah_api::routes::wa::BridgeAuth;
#[cfg(feature = "postgres")]
use toolaah_clock::Mono;
#[cfg(feature = "postgres")]
use toolaah_docs::docstore::{AssetState, CHUNK_GAP, CHUNK_SIZE, NewAsset, Storage};
use toolaah_docs::docstore::{MAX_BYTES, MAX_UPLOADS};
#[cfg(feature = "postgres")]
use toolaah_docs::pg::PgStorage;
use toolaah_ports::{Error, ErrorCode};

use super::contacts::authorize;
use crate::state::AppState;

/// Media upload path (CR-177).
pub const MEDIA: &str = "/v1/wa/media/{sha256}";
/// The paths `app.rs` mounts [`router`] at, one `route_service` each.
pub const PATHS: [&str; 1] = [MEDIA];
/// The `asset.mime` values an upload may set; anything else is `application/octet-stream`.
const MIMES: [&str; 4] = [
    "application/pdf",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "image/jpeg",
    "image/png",
];
const OCTET_STREAM: &str = "application/octet-stream";

/// What the upload handler needs.
#[derive(Clone)]
struct Media {
    auth: Arc<dyn BridgeAuth>,
    state: AppState,
    uploads: Arc<Semaphore>,
}

/// A router with exactly `PUT` [`MEDIA`] over `state`: `auth` checks the bearer. One router holds
/// one [`MAX_UPLOADS`] limiter.
pub fn router(auth: Arc<dyn BridgeAuth>, state: AppState) -> Router {
    Router::new().route(MEDIA, put(upload)).with_state(Media {
        auth,
        state,
        uploads: Arc::new(Semaphore::new(MAX_UPLOADS)),
    })
}

/// The steps in the module doc. `{sha256}` is read from the URI, not with `Path`: mounted by
/// `route_service` under the same pattern, the outer router's capture reaches this one too, so a
/// one-value `Path` extractor would fail (500).
async fn upload(
    State(m): State<Media>,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, Problem> {
    if headers.get(AUTHORIZATION).is_none() {
        return Err(Error::new(ErrorCode::Unauthorized, "bridge bearer missing or wrong").into());
    }
    authorize(&headers, &*m.auth)?;
    let sha256 = uri.path().strip_prefix("/v1/wa/media/").unwrap_or_default();
    let sha = sha256_bytes(sha256).ok_or_else(|| invalid("sha256 must be 64 lowercase hex"))?;
    store(&m, sha256, sha, &headers, body).await
}

#[cfg(feature = "postgres")]
async fn store(
    m: &Media,
    hex: &str,
    sha: [u8; 32],
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, Problem> {
    let Some(pg) = &m.state.pg else {
        return Ok(toolaah_api::edge::unset_slot());
    };
    let storage = PgStorage::new(pg.writes().clone());
    if storage.asset_state(sha).await? == Some(AssetState::Complete) {
        return Ok(answer(StatusCode::OK, hex));
    }
    let bytes = read_capped(headers, body).await?;
    let got: Vec<u8> = sqlx::query_scalar("select sha256($1::bytea)")
        .bind(bytes.as_slice())
        .fetch_one(pg.reads())
        .await
        .map_err(|_| Error::new(ErrorCode::Internal, "sha256 of the upload not computed"))?;
    if got.as_slice() != sha.as_slice() {
        return Err(invalid("body sha256 does not match the path"));
    }
    let Ok(_permit) = m.uploads.try_acquire() else {
        return Err(Error::new(ErrorCode::Busy, "2 media uploads already running").into());
    };
    // MAX_BYTES fits in i32, so the casts below cannot truncate.
    storage
        .upsert_asset(NewAsset {
            sha256: sha,
            size: bytes.len() as i32,
            chunks: bytes.len().div_ceil(CHUNK_SIZE) as i32,
            mime: mime(headers),
        })
        .await?;
    let clock = &m.state.clock;
    let mut last_commit: Option<Mono> = None;
    for (seq, chunk) in (0..).zip(bytes.chunks(CHUNK_SIZE)) {
        if let Some(prev) = last_commit {
            let due = Mono::from_duration(prev.as_duration().saturating_add(CHUNK_GAP));
            clock.sleep_until(due).await;
        }
        storage.write_chunk(sha, seq, chunk.to_vec()).await?;
        last_commit = Some(clock.monotonic());
    }
    storage.mark_complete(sha).await?;
    Ok(answer(StatusCode::CREATED, hex))
}

/// Without the `postgres` feature there is no store: 503 / 3004 after the checks before it.
#[cfg(not(feature = "postgres"))]
async fn store(
    _: &Media,
    _: &str,
    _: [u8; 32],
    _: &HeaderMap,
    _: Body,
) -> Result<Response, Problem> {
    Ok(toolaah_api::edge::unset_slot())
}

/// `{"sha256": "<hex>"}` with `status`.
fn answer(status: StatusCode, hex: &str) -> Response {
    (status, axum::Json(json!({ "sha256": hex }))).into_response()
}

/// 422 / 1001.
fn invalid(detail: &'static str) -> Problem {
    Error::new(ErrorCode::Validation, detail).into()
}

/// 413 / 1004.
fn too_large() -> Problem {
    Error::new(ErrorCode::PayloadTooLarge, "media is larger than 10 MB").into()
}

/// The whole body, at most [`MAX_BYTES`]; a larger `Content-Length` is refused before reading.
#[cfg_attr(not(feature = "postgres"), allow(dead_code))]
async fn read_capped(headers: &HeaderMap, mut body: Body) -> Result<Vec<u8>, Problem> {
    let declared = headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    if declared.is_some_and(|n| n > MAX_BYTES as u64) {
        return Err(too_large());
    }
    let mut out = Vec::new();
    while let Some(frame) = poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
        let frame = frame.map_err(|_| invalid("upload body not read"))?;
        if let Ok(data) = frame.into_data() {
            if out.len().saturating_add(data.len()) > MAX_BYTES {
                return Err(too_large());
            }
            out.extend_from_slice(&data);
        }
    }
    if out.is_empty() {
        return Err(invalid("upload body is empty"));
    }
    Ok(out)
}

/// `asset.mime` from `Content-Type` (parameters ignored): one of [`MIMES`], else octet-stream.
#[cfg_attr(not(feature = "postgres"), allow(dead_code))]
fn mime(headers: &HeaderMap) -> &'static str {
    let given = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase())
        .unwrap_or_default();
    MIMES
        .into_iter()
        .find(|m| *m == given)
        .unwrap_or(OCTET_STREAM)
}

/// The 32 bytes of a 64-char lowercase hex sha256; `None` for anything else.
fn sha256_bytes(hex: &str) -> Option<[u8; 32]> {
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let raw = hex.as_bytes();
    if raw.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    let (pairs, _) = raw.as_chunks::<2>();
    for (byte, [hi, lo]) in out.iter_mut().zip(pairs) {
        *byte = (digit(*hi)? << 4) | digit(*lo)?;
    }
    Some(out)
}
