//! M25 read and health routes (U1.64): `GET /dashboard`, `/status`, `/pending`, `/events` on the
//! M26 `Read` port, and `/healthz`, `/readyz` (04-lld/00-contracts-api.md §1, §4; paths/read.yaml).
//! `/status` also carries the core `rss_bytes` (CR-099).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};
use toolaah_metrics::metrics::process_rss_bytes;
use toolaah_ports::{Error, ErrorCode, FieldErr, Page, PageReq};

use crate::edge::{AppState, Problem};

/// Page size when the query has no `limit` (spec assumption).
const DEFAULT_LIMIT: u16 = 50;
/// Largest page `limit` (paths/read.yaml).
const MAX_LIMIT: u16 = 200;

type Params = Query<Vec<(String, String)>>;

/// The read view routes, mounted under `/v1` inside the edge stack.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/dashboard", get(dashboard))
        .route("/status", get(status))
        .route("/pending", get(pending))
        .route("/events", get(events))
}

/// `GET /healthz`: the process is up; no port call.
pub async fn healthz() -> StatusCode {
    StatusCode::OK
}

/// `GET /readyz`: 200 with quorum, else 503 `QUORUM_LOST`.
pub async fn readyz(State(state): State<AppState>) -> Result<StatusCode, Problem> {
    match state.db.quorum_probe().await {
        Ok(()) => Ok(StatusCode::OK),
        Err(e) => Err(Error::new(ErrorCode::QuorumLost, e.detail).into()),
    }
}

async fn dashboard(
    State(state): State<AppState>,
    Query(q): Params,
) -> Result<Json<Value>, Problem> {
    let page = page_req(&q).map_err(|f| invalid(vec![f]))?;
    render(state.read.dashboard(page).await?)
}

/// The page plus `rss_bytes`, the core process `VmRSS` read now (CR-099); absent when the
/// platform gives none.
async fn status(State(state): State<AppState>, Query(q): Params) -> Result<Json<Value>, Problem> {
    let page = page_req(&q).map_err(|f| invalid(vec![f]))?;
    let Json(mut body) = render(state.read.status(page).await?)?;
    if let (Some(rss), Value::Object(map)) = (process_rss_bytes(), &mut body) {
        map.insert("rss_bytes".into(), rss.into());
    }
    Ok(Json(body))
}

async fn pending(State(state): State<AppState>, Query(q): Params) -> Result<Json<Value>, Problem> {
    let page = page_req(&q).map_err(|f| invalid(vec![f]))?;
    render(state.read.pending(page).await?)
}

async fn events(State(state): State<AppState>, Query(q): Params) -> Result<Json<Value>, Problem> {
    let object_id = match param(&q, "object_id").map(str::parse::<i64>) {
        None => Ok(None),
        Some(Ok(id)) => Ok(Some(id)),
        Some(Err(_)) => Err(FieldErr::new("object_id", "int64")),
    };
    let (page, object_id) = match (page_req(&q), object_id) {
        (Ok(page), Ok(id)) => (page, id),
        (page, id) => return Err(invalid(page.err().into_iter().chain(id.err()).collect())),
    };
    let object_type = param(&q, "object_type").map(str::to_string);
    render(state.read.events(object_type, object_id, page).await?)
}

fn param<'a>(q: &'a [(String, String)], name: &str) -> Option<&'a str> {
    q.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// `cursor` and `limit` (1 to 200, default 50).
fn page_req(q: &[(String, String)]) -> Result<PageReq, FieldErr> {
    let limit = match param(q, "limit") {
        None => DEFAULT_LIMIT,
        Some(v) => match v.parse::<u16>() {
            Ok(n) if (1..=MAX_LIMIT).contains(&n) => n,
            _ => return Err(FieldErr::new("limit", "integer 1..=200")),
        },
    };
    let mut page = PageReq::new(limit);
    page.cursor = param(q, "cursor").map(str::to_string);
    Ok(page)
}

/// 422 `VALIDATION` listing each bad query parameter.
fn invalid(fields: Vec<FieldErr>) -> Problem {
    let mut err = Error::new(ErrorCode::Validation, "invalid query parameter");
    err.fields.extend(fields);
    err.into()
}

/// `{items, next_cursor}` with each item parsed as a JSON object; a bad item is 500 `INTERNAL`.
fn render(page: Page) -> Result<Json<Value>, Problem> {
    let items = page
        .items
        .iter()
        .map(|s| match serde_json::from_str::<Value>(s) {
            Ok(v @ Value::Object(_)) => Ok(v),
            _ => Err(Problem::from(Error::new(
                ErrorCode::Internal,
                "read item is not a JSON object",
            ))),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Json(
        json!({"items": items, "next_cursor": page.next_cursor}),
    ))
}
