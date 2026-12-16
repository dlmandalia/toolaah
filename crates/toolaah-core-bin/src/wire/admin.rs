//! ORDER: 40
//! Wires recon, asks, settings and vaults. Seed created by U0.9; owned by U2.07.
//!
//! Unit row (04-lld/02-w2-wiring §2): `Recon` (M19), `Asks` (M20), `Settings` (M04), `Sheet`
//! (M27). `Settings` is the M04 impl `Deps` already holds. `Recon`, `Asks` and `Sheet` stay unset
//! (mock in test, exit 4 in prod): their crates are not core-bin dependencies and export no port
//! impl yet (evidence/U2.07/defects.md).
//!
//! CR-168 (D-648): [`requeue_router`] serves `POST` [`REQUEUE`], the ops way to put outbox rows
//! that ended `DEAD` back to `NEW` with attempts 0, due now (`OutboxStore::requeue_dead`). Core has
//! no admin role or login (FR-1, FR-4), so the route takes the bridge bearer as its admin auth.
//! Checks, in order:
//! 1. `Authorization: Bearer <bridge token>`, whatever `X-Source` says: missing or wrong is 401 /
//!    1005, with no store call.
//! 2. `X-Actor`, 1 to 64 bytes of `[A-Za-z0-9._@-]`, else 422 / 1001.
//! 3. The body, exactly `{"ids":[...]}` with 1 to 100 distinct positive integers (a repeated id
//!    counts once), else 422 / 1001.
//! 4. No store (no `PgDb`) is 503 / 3004.
//!
//! Success is 200 `{"requeued":[..],"unchanged":[..]}`, both ascending, then one stderr line naming
//! the actor and both id lists. Rows not `DEAD` and unknown ids are `unchanged`, so a repeat call
//! changes nothing. `app::router` mounts the router at [`PATHS`] inside its own `edge::wrap`, with
//! the api's `bridge_auth` or a deny-all one, and the store from [`requeue_store`]. The route has no
//! `contracts/openapi` entry yet (evidence/CR-168/defects.md).

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Value, json};
use toolaah_api::edge::Problem;
use toolaah_api::routes::wa::BridgeAuth;
use toolaah_outbox::queue::OutboxStore;
use toolaah_ports::{Error, ErrorCode, FieldErr};
use toolaah_types::OutboxId;

use super::contacts::invalid;
use crate::state::{AppState, Deps, StateBuilder};

/// Outbox requeue path (CR-168).
pub const REQUEUE: &str = "/v1/ops/outbox/requeue";
/// The paths `app.rs` mounts [`requeue_router`] at, one `route_service` each.
pub const PATHS: [&str; 1] = [REQUEUE];
/// Most ids one requeue call takes.
pub const MAX_IDS: usize = 100;
/// Longest `X-Actor`, in bytes.
pub const MAX_ACTOR: usize = 64;

/// Sets this unit's port slots from `deps`; no I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    b.set_settings(deps.settings.clone());
}

/// What the requeue handler needs.
#[derive(Clone)]
struct Requeue {
    auth: Arc<dyn BridgeAuth>,
    store: Option<Arc<dyn OutboxStore>>,
}

/// A router with exactly `POST` [`REQUEUE`]: `auth` checks the bearer and `store` holds the rows;
/// `None` answers 503 / 3004.
pub fn requeue_router(auth: Arc<dyn BridgeAuth>, store: Option<Arc<dyn OutboxStore>>) -> Router {
    Router::new()
        .route(REQUEUE, post(requeue))
        .with_state(Requeue { auth, store })
}

/// The requeue store for `s`: an unscoped `PgOutboxStore` on the `PgDb` outbox pool, or `None`
/// without a `PgDb`.
pub fn requeue_store(s: &AppState) -> Option<Arc<dyn OutboxStore>> {
    #[cfg(feature = "postgres")]
    if let Some(pg) = &s.pg {
        return Some(Arc::new(toolaah_outbox::pg::PgOutboxStore::new(
            pg.outbox().clone(),
        )));
    }
    #[cfg(not(feature = "postgres"))]
    let _ = s;
    None
}

/// 200 `{requeued, unchanged}` after the checks in the module doc.
async fn requeue(
    State(r): State<Requeue>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Problem> {
    if !bearer_ok(&headers, &*r.auth) {
        return Err(Error::new(ErrorCode::Unauthorized, "bridge bearer missing or wrong").into());
    }
    let actor = actor(&headers)?;
    let ids = ids(&body)?;
    let Some(store) = &r.store else {
        return Ok(toolaah_api::edge::unset_slot());
    };
    let asked: Vec<OutboxId> = ids.iter().copied().map(OutboxId::new).collect();
    let changed: BTreeSet<i64> = store
        .requeue_dead(&asked)
        .await?
        .iter()
        .map(|id| id.get())
        .collect();
    let requeued: Vec<i64> = changed.iter().copied().collect();
    let unchanged: Vec<i64> = ids.difference(&changed).copied().collect();
    eprintln!(
        "toolaah-core-bin: outbox requeue by {actor}: requeued {requeued:?} unchanged {unchanged:?}"
    );
    Ok(Json(json!({"requeued": requeued, "unchanged": unchanged})).into_response())
}

/// True only for `Authorization: Bearer <token>` with a token `auth` verifies.
fn bearer_ok(headers: &HeaderMap, auth: &dyn BridgeAuth) -> bool {
    headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim())
        .is_some_and(|token| !token.is_empty() && auth.verify(token))
}

/// `X-Actor`: 1 to [`MAX_ACTOR`] bytes of `[A-Za-z0-9._@-]`.
fn actor(headers: &HeaderMap) -> Result<String, Problem> {
    let ok = |a: &&str| {
        (1..=MAX_ACTOR).contains(&a.len())
            && a.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._@-".contains(&b))
    };
    headers
        .get("X-Actor")
        .and_then(|v| v.to_str().ok())
        .filter(ok)
        .map(str::to_owned)
        .ok_or_else(|| {
            invalid(
                "X-Actor must be 1 to 64 of [A-Za-z0-9._@-]",
                vec![FieldErr::new("X-Actor", "pattern")],
            )
        })
}

/// The distinct ids of a body that is exactly `{"ids":[...]}` with 1 to [`MAX_IDS`] distinct
/// positive integers.
fn ids(body: &Bytes) -> Result<BTreeSet<i64>, Problem> {
    let refuse = || {
        invalid(
            "body must be {\"ids\":[...]} with 1 to 100 positive integer ids",
            vec![FieldErr::new("ids", "ids")],
        )
    };
    let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(body) else {
        return Err(refuse());
    };
    let (1, Some(Value::Array(list))) = (obj.len(), obj.get("ids")) else {
        return Err(refuse());
    };
    let ids = list
        .iter()
        .map(|v| v.as_i64().filter(|id| *id > 0))
        .collect::<Option<BTreeSet<i64>>>()
        .ok_or_else(refuse)?;
    if ids.is_empty() || ids.len() > MAX_IDS {
        return Err(refuse());
    }
    Ok(ids)
}
