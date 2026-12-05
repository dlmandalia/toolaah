//! ORDER: 94
//! Wires the M32 query escalate routes (U2.53; 04-lld/09-delta-v048-api.md §1;
//! paths/query_escalate.yaml; FR-150, FR-151, FR-2): `POST /asks/{id}/escalate`, `GET /banners`
//! and `PUT /dest-jid/{jid}`, relative to `/v1`.
//!
//! Each handler checks the request, then makes one call through the [`EscalateApi`] seam; the
//! escalate txn, banner insert, outbox handoff and dest_jid pin stay in U2.51. Writes take the
//! structured FR-2 [`Actor`] (UI button or WA tap, R5), checked before any call; the bridge bearer
//! is checked first and a `{wa_jid}` actor needs it (`invoice::input`, 401 / 1005). This kind has
//! no clerk resend route of any shape (R3-3); the banner is the guaranteed channel. 2021 and 2022
//! are not in contracts/errors.toml yet, so their bodies are built here
//! (evidence/U2.53/defects.md).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use toolaah_api::edge::Problem;
use toolaah_api::routes::wa::BridgeAuth;
use toolaah_ports::{Error, FieldErr};
use toolaah_types::AskId;

use super::contacts::invalid;
use super::invoice::{Actor, Refusal, Takes, coded, input, path_id};

/// Boxed `Send` future of an [`EscalateApi`] call.
pub type QeFut<T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send>>;

/// Result of an escalate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EscalateReply {
    Escalated { banner_id: i64, outbox_id: i64 },
    NotOpen,
}

/// One banner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BannerItem {
    pub ask_id: i64,
    pub at: String,
    pub actor: String,
}

/// One page of banners.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BannerPage {
    pub items: Vec<BannerItem>,
    pub next_cursor: Option<String>,
}

/// A destination class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DestClass {
    LksGroup,
    DipenAdmin,
}

/// Result of a dest-jid write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DestJidReply {
    Saved { allowlist_version: i64 },
    Pinned,
}

/// The U2.51 logic behind the routes.
pub trait EscalateApi: Send + Sync {
    fn escalate(&self, ask_id: AskId, actor: Actor) -> QeFut<EscalateReply>;
    fn banners(&self, cursor: Option<String>) -> QeFut<BannerPage>;
    fn put_dest_jid(
        &self,
        jid: String,
        class: DestClass,
        expected_version: i32,
        actor: Actor,
    ) -> QeFut<DestJidReply>;
}

/// Routes relative to `/v1`; `auth` checks the bridge bearer. No resend route, by rule R3-3.
pub fn router(api: Arc<dyn EscalateApi>, auth: Arc<dyn BridgeAuth>) -> Router {
    Router::new()
        .route("/asks/{id}/escalate", post(escalate))
        .route("/banners", get(banners))
        .route("/dest-jid/{jid}", put(put_dest_jid))
        .with_state(api)
        .layer(Extension(auth))
}

fn port(e: Error) -> Refusal {
    Problem::from(e).into()
}

/// 200 `{ask, banner_id, outbox_id}`; U2.51 answers a repeat with the first result (NFR-17).
async fn escalate(
    State(api): State<Arc<dyn EscalateApi>>,
    Extension(auth): Extension<Arc<dyn BridgeAuth>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    let (_, actor) = input(&headers, &*auth, &body, Takes::Any)?;
    let id = path_id(&id)?;
    match api.escalate(AskId::new(id), actor).await.map_err(port)? {
        EscalateReply::Escalated {
            banner_id,
            outbox_id,
        } => Ok(Json(json!({
            "ask": "ESCALATED",
            "banner_id": banner_id,
            "outbox_id": outbox_id,
        }))
        .into_response()),
        // TODO(U2.50): `ErrorCode` has no 2021 yet (evidence/U2.53/defects.md D1).
        EscalateReply::NotOpen => Err(coded(
            409,
            "QUERY_ESCALATE_STATE",
            2021,
            "ask is not OPEN".to_owned(),
        )),
    }
}

#[derive(Deserialize)]
struct Page {
    cursor: Option<String>,
}

async fn banners(
    State(api): State<Arc<dyn EscalateApi>>,
    Query(page): Query<Page>,
) -> Result<Response, Refusal> {
    let page = api.banners(page.cursor).await.map_err(port)?;
    let items: Vec<Value> = page
        .items
        .iter()
        .map(|b| json!({"ask_id": b.ask_id, "at": b.at, "actor": b.actor}))
        .collect();
    let mut body = json!({"items": items});
    if let Some(cursor) = page.next_cursor {
        body["next_cursor"] = json!(cursor);
    }
    Ok(Json(body).into_response())
}

async fn put_dest_jid(
    State(api): State<Arc<dyn EscalateApi>>,
    Extension(auth): Extension<Arc<dyn BridgeAuth>>,
    Path(jid): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    let (obj, actor) = input(&headers, &*auth, &body, Takes::Any)?;
    let mut fields = Vec::new();
    let class = match obj.get("class").and_then(Value::as_str) {
        Some("lks_group") => Some(DestClass::LksGroup),
        Some("dipen_admin") => Some(DestClass::DipenAdmin),
        _ => {
            fields.push(FieldErr::new("class", "enum"));
            None
        }
    };
    let expected = obj
        .get("expected_version")
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        .filter(|v| *v >= 0);
    if expected.is_none() {
        fields.push(FieldErr::new("expected_version", "integer"));
    }
    let (Some(class), Some(expected), true) = (class, expected, fields.is_empty()) else {
        return Err(invalid("invalid request body", fields).into());
    };
    match api
        .put_dest_jid(jid, class, expected, actor)
        .await
        .map_err(port)?
    {
        DestJidReply::Saved { allowlist_version } => {
            Ok(Json(json!({"allowlist_version": allowlist_version})).into_response())
        }
        // TODO(U2.50): `ErrorCode` has no 2022 yet (evidence/U2.53/defects.md D1).
        DestJidReply::Pinned => Err(coded(
            409,
            "DEST_JID_PINNED",
            2022,
            "the FR-60 Bullion JID cannot change class while a booking_post is live".to_owned(),
        )),
    }
}
