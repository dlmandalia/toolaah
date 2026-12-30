//! ORDER: 92
//! Wires the M25 invoice routes (U2.53; 04-lld/09-delta-v048-api.md §1; paths/invoice.yaml;
//! FR-152, FR-155, FR-156, FR-2): `POST /invoices`, `/invoices/{id}/current`,
//! `/invoices/{id}/bind-prompt`, `/invoices/confirm` and `/wa/invoices/confirm`, relative to `/v1`.
//!
//! Each handler checks the body, then calls the U2.52 logic through the [`InvoiceApi`] seam; the
//! state machine, CAS, token store and transactions stay in U2.52 (`toolaah_docs::invoice`). No
//! route binds as a side effect: only a confirm with a `bind_token` naming its exact old/new pair
//! reaches [`InvoiceApi::confirm`] (409 / 2023 otherwise). Every write takes a structured FR-2
//! [`Actor`], checked here before any call and passed on unchanged. The bridge bearer is checked
//! first (core-v1.yaml `Access`); the WA confirm and any `{wa_jid}` actor need it (401 / 1005).
//! 2019-2025 are not in contracts/errors.toml yet, so their problem bodies are built here
//! (evidence/U2.53/defects.md).
//!
//! The WA confirm's claim key is its `Idempotency-Key` header, byte for byte (ADR-038 Q1): a
//! missing, empty or non-visible-ASCII key, or an `X-Msg-Id` that differs from it, is 422 / 1001
//! before any [`InvoiceApi`] call. The body `msg_claim_id` is still required but never used.
//!
//! [`PgInvoiceApi`] is the PostgreSQL adapter (CR-116). Each call begins one `READ COMMITTED`
//! transaction on the `PgDb` writes pool; the invoice store, the toolaah-notes DN adjust store and
//! the `Box<dyn Tx>` handed to the U2.52 txns (and through it every `Ledger::append`) all run on
//! that one transaction. It commits on `Ok` and rolls back on `Err`, except the first-CURRENT
//! loser: once the store has rolled back to `first_current`, the transaction commits before the
//! 2019 goes out, so the FR-156 notice persists (txn.md §2). Every statement is a `sql` constant;
//! the only text here is the `gen_random_uuid()` read of the FR-156 token and
//! `OUTBOX_SHEET_MIRROR_UNLESS_DISABLED`, the CR-212 (ADR-051 ruling 6) `invoice_sheet_mirror`
//! insert that adds no row while Settings `features.sheet` is `"disabled"`. [`wire`] sets the
//! `AppState` invoice slot from the `Deps` handle, and `app.rs` step 10 mounts [`routes`].
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use axum::Extension;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, post};
use axum::{Json, Router};
use serde_json::{Map, Value, json};
use sqlx::encode::IsNull;
use sqlx::error::BoxDynError;
use sqlx::postgres::types::Oid;
use sqlx::postgres::{
    PgArgumentBuffer, PgArguments, PgConnection, PgRow, PgTypeInfo, PgValueFormat,
};
use sqlx::query::Query;
use sqlx::{Postgres, Row, Transaction, ValueRef};
use tokio::sync::Mutex;
use toolaah_api::edge::{Problem, unset_slot};
use toolaah_api::routes::wa::BridgeAuth;
use toolaah_clock::{Clock, IstDate};
use toolaah_db::db::PgDb;
use toolaah_docs::invoice::sql;
use toolaah_docs::invoice::{
    AdjustInput, ConfirmChannel, ConfirmRequest, Confirmed, FirstCurrent, IngestRequest, Ingested,
    InvoiceAdjust, InvoiceError, InvoiceEvent, InvoiceHead, InvoiceRow, InvoiceStatus,
    InvoiceStore, LksNotice, StoreError, TokenSource, bind_prompt as prompt_txn,
    confirm as confirm_txn, first_current as first_current_txn, ingest as ingest_txn,
};
use toolaah_notes::invoice_adjust::{
    self, ADJUST_INSERT, ADJUST_READ, AdjustError, AdjustRequest, AdjustRow, AdjustStore,
    AdjustStoreError, NOTE_ADJUST, NOTE_LOCK_BY_REF,
};
use toolaah_ports::{Error, ErrorCode, FieldErr, Ledger, NewEvent, Param, Source, Tx};
use toolaah_types::Version;

use super::contacts::{authorize, invalid, object};
use crate::state::{Deps, StateBuilder};

/// Boxed `Send` future of an [`InvoiceApi`] call.
pub type InvFut<T> = Pin<Box<dyn Future<Output = Result<T, InvoiceError>> + Send>>;

/// A declared FR-2 actor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Actor {
    Ui { user: String, device_id: String },
    Wa { wa_jid: String },
}

/// `POST /invoices` body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ingest {
    pub issuer_id: i64,
    pub invoice_no: String,
    pub fy: Option<String>,
    pub document_date: Option<IstDate>,
    pub party_id: Option<i64>,
    pub booking_id: Option<i64>,
    pub do_id: Option<i64>,
    pub payload: String,
    pub actor: Actor,
}

/// An FR-156 prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompted {
    pub token: String,
    pub prompt: String,
    pub created: bool,
}

/// Which confirm route; the WA one carries the claim key from `Idempotency-Key`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Channel {
    Ui,
    Wa { msg_claim_key: String },
}

/// A confirm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    pub channel: Channel,
    pub old_invoice_id: i64,
    pub new_invoice_id: i64,
    pub bind_token: String,
    pub expected_old: i32,
    pub expected_new: i32,
    pub actor: Actor,
}

/// The U2.52 logic behind the routes.
pub trait InvoiceApi: Send + Sync {
    fn ingest(&self, req: Ingest) -> InvFut<Ingested>;
    fn first_current(&self, id: i64, expected_version: i32, actor: Actor) -> InvFut<FirstCurrent>;
    fn bind_prompt(
        &self,
        old_invoice_id: i64,
        new_invoice_id: i64,
        actor: Actor,
    ) -> InvFut<Prompted>;
    fn token_pair(&self, token: String) -> InvFut<Option<(i64, i64)>>;
    fn confirm(&self, req: Confirm) -> InvFut<Confirmed>;
}

/// Routes relative to `/v1`; `auth` checks the bridge bearer.
pub fn router(api: Arc<dyn InvoiceApi>, auth: Arc<dyn BridgeAuth>) -> Router {
    Router::new()
        .route("/invoices", post(ingest))
        .route("/invoices/confirm", post(confirm_ui))
        .route("/invoices/{id}/current", post(first_current))
        .route("/invoices/{id}/bind-prompt", post(bind_prompt))
        .route("/wa/invoices/confirm", post(confirm_wa))
        .with_state(api)
        .layer(Extension(auth))
}

/// Which actor shapes a route takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Takes {
    Any,
    Ui,
    Wa,
}

/// The FR-2 `actor`: exactly `{user, device_id}` (both non-blank) or exactly `{wa_jid}` (a
/// `local@domain` JID), and of the kind the route `takes`; anything else is 422 / 1001.
pub(crate) fn actor(obj: &Map<String, Value>, takes: Takes) -> Result<Actor, Problem> {
    let bad = |rule| invalid("invalid actor", vec![FieldErr::new("actor", rule)]);
    let Some(Value::Object(a)) = obj.get("actor") else {
        return Err(bad(if obj.contains_key("actor") {
            "object"
        } else {
            "required"
        }));
    };
    let text = |k: &str| {
        a.get(k)
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
    };
    let actor = match a.len() {
        2 => Actor::Ui {
            user: text("user").ok_or_else(|| bad("user"))?,
            device_id: text("device_id").ok_or_else(|| bad("device_id"))?,
        },
        1 => {
            let jid = text("wa_jid").ok_or_else(|| bad("shape"))?;
            let is_jid = jid.split_once('@').is_some_and(|(l, d)| {
                !l.is_empty() && !d.is_empty() && !jid.contains(char::is_whitespace)
            });
            if !is_jid {
                return Err(bad("wa_jid"));
            }
            Actor::Wa { wa_jid: jid }
        }
        _ => return Err(bad("shape")),
    };
    match (takes, &actor) {
        (Takes::Ui, Actor::Wa { .. }) | (Takes::Wa, Actor::Ui { .. }) => Err(bad("channel")),
        _ => Ok(actor),
    }
}

/// A refusal on its way out: a `Problem`, or a 2019-2025 body built here.
pub(crate) struct Refusal(Box<Response>);

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        *self.0
    }
}

impl From<Problem> for Refusal {
    fn from(p: Problem) -> Refusal {
        Refusal(Box::new(p.into_response()))
    }
}

/// Per-process counter for the `trace_id` of the bodies built here.
static TRACE: AtomicU64 = AtomicU64::new(1);

/// RFC 9457 body for a 04-lld/00-error-codes-2.md code `errors.toml` does not list yet.
// TODO(U2.50): use `Problem` once `ErrorCode` has 2019-2025 (evidence/U2.53/defects.md D1).
pub(crate) fn coded(status: u16, code: &'static str, code_num: u16, detail: String) -> Refusal {
    let trace = TRACE.fetch_add(1, Ordering::Relaxed);
    let body = json!({
        "type": format!("urn:toolaah:err:{code}"),
        "title": code,
        "status": status,
        "code": code,
        "code_num": code_num,
        "detail": detail,
        "fields": [],
        "trace_id": format!("m25-{trace}"),
    });
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut res = (status, Json(body)).into_response();
    res.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/problem+json"),
    );
    Refusal(Box::new(res))
}

/// A U2.52 error as its 00-error-codes-2.md answer; a guard names a rule, so its detail is generic.
fn refused(e: InvoiceError) -> Refusal {
    let status = match e {
        InvoiceError::Check(_) => 400,
        InvoiceError::State(_)
        | InvoiceError::BindTokenStale
        | InvoiceError::GuardTripped { .. }
        | InvoiceError::MsgClaimRequired => 409,
        InvoiceError::Port(e) => return Problem::from(e).into(),
        InvoiceError::Triggers(_) | InvoiceError::AmountOverflow | InvoiceError::LineTarget => {
            let err = Error::new(ErrorCode::Internal, "invoice triggers missing");
            return Problem::from(err).into();
        }
    };
    let detail = match &e {
        InvoiceError::GuardTripped { .. } => "invoice guard tripped".to_owned(),
        e => e.to_string(),
    };
    coded(status, e.name(), e.code(), detail)
}

fn stale_token() -> Refusal {
    refused(InvoiceError::BindTokenStale)
}

/// A path id; anything but an integer is 404 / 1003.
pub(crate) fn path_id(raw: &str) -> Result<i64, Problem> {
    raw.parse()
        .map_err(|_| Error::new(ErrorCode::NotFound, "not found").into())
}

/// The route's `{id}`. Mounted by `app.rs` (`route_service` at the full path), the outer route's
/// `{id}` comes first and this router's own last, so the last one is taken.
fn id_param(params: &[(String, String)]) -> &str {
    params
        .iter()
        .rev()
        .find(|(k, _)| k == "id")
        .map_or("", |(_, v)| v.as_str())
}

fn int(obj: &Map<String, Value>, name: &'static str, fields: &mut Vec<FieldErr>) -> Option<i64> {
    match obj.get(name) {
        None | Some(Value::Null) => None,
        Some(v) => {
            let n = v.as_i64();
            if n.is_none() {
                fields.push(FieldErr::new(name, "integer"));
            }
            n
        }
    }
}

fn required<T>(v: Option<T>, name: &'static str, fields: &mut Vec<FieldErr>) -> Option<T> {
    if v.is_none() && !fields.iter().any(|f| f.path == name) {
        fields.push(FieldErr::new(name, "required"));
    }
    v
}

/// An `expected_version` style integer, 1 or more.
fn version(v: Option<&Value>, name: &'static str, fields: &mut Vec<FieldErr>) -> Option<i32> {
    let v = v
        .and_then(Value::as_i64)
        .filter(|v| *v >= 1)
        .and_then(|v| i32::try_from(v).ok());
    if v.is_none() {
        fields.push(FieldErr::new(name, "integer"));
    }
    v
}

fn text(
    obj: &Map<String, Value>,
    name: &'static str,
    fields: &mut Vec<FieldErr>,
) -> Option<String> {
    match obj.get(name) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(_) => {
            fields.push(FieldErr::new(name, "string"));
            None
        }
    }
}

/// A real calendar date written exactly `YYYY-MM-DD`.
fn date(raw: &str) -> Option<IstDate> {
    let b = raw.as_bytes();
    let shaped = b.len() == 10
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            _ => c.is_ascii_digit(),
        });
    if !shaped {
        return None;
    }
    let year: i32 = raw.get(0..4)?.parse().ok()?;
    let month: u8 = raw.get(5..7)?.parse().ok()?;
    let day: u8 = raw.get(8..10)?.parse().ok()?;
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (1..=last)
        .contains(&day)
        .then_some(IstDate { year, month, day })
}

fn checked(fields: Vec<FieldErr>) -> Result<(), Refusal> {
    if fields.is_empty() {
        Ok(())
    } else {
        Err(invalid("invalid request body", fields).into())
    }
}

/// The bridge bearer (core-v1.yaml `Access`, as `contacts::authorize`), then the body object and
/// its actor. A wrong bearer, or `X-Source: wa` without one, is 401 / 1005 before the body is read.
/// A WA identity comes only from the bridge: the WA route, or a `{wa_jid}` actor on any route,
/// without a valid bearer is 401 / 1005; `X-Source: wa` with a UI actor is 422 / 1001.
pub(crate) fn input(
    headers: &HeaderMap,
    auth: &dyn BridgeAuth,
    body: &Bytes,
    takes: Takes,
) -> Result<(Map<String, Value>, Actor), Refusal> {
    authorize(headers, auth)?;
    let bridged = headers.contains_key(AUTHORIZATION);
    let unbridged = || {
        Error::new(
            ErrorCode::Unauthorized,
            "a WA identity needs the bridge bearer",
        )
    };
    if takes == Takes::Wa && !bridged {
        return Err(Problem::from(unbridged()).into());
    }
    let obj = object(body)?;
    let actor = actor(&obj, takes)?;
    let wa_source = headers
        .get("X-Source")
        .is_some_and(|v| v.as_bytes() == b"wa");
    match actor {
        Actor::Wa { .. } if !bridged => Err(Problem::from(unbridged()).into()),
        Actor::Ui { .. } if wa_source => Err(invalid(
            "X-Source wa needs a WA actor",
            vec![FieldErr::new("actor", "channel")],
        )
        .into()),
        _ => Ok((obj, actor)),
    }
}

async fn ingest(
    State(api): State<Arc<dyn InvoiceApi>>,
    Extension(auth): Extension<Arc<dyn BridgeAuth>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    let (obj, actor) = input(&headers, &*auth, &body, Takes::Any)?;
    let mut f = Vec::new();
    let issuer_id = int(&obj, "issuer_id", &mut f);
    let issuer_id = required(issuer_id, "issuer_id", &mut f);
    let invoice_no = text(&obj, "invoice_no", &mut f);
    let invoice_no = required(invoice_no, "invoice_no", &mut f);
    let fy = text(&obj, "fy", &mut f);
    let document_date = match text(&obj, "document_date", &mut f) {
        None => None,
        Some(raw) => {
            let d = date(&raw);
            if d.is_none() {
                f.push(FieldErr::new("document_date", "date"));
            }
            d
        }
    };
    let party_id = int(&obj, "party_id", &mut f);
    let booking_id = int(&obj, "booking_id", &mut f);
    let do_id = int(&obj, "do_id", &mut f);
    let payload = match obj.get("payload") {
        Some(p @ Value::Object(_)) => Some(p.to_string()),
        _ => {
            f.push(FieldErr::new("payload", "object"));
            None
        }
    };
    checked(f)?;
    let (Some(issuer_id), Some(invoice_no), Some(payload)) = (issuer_id, invoice_no, payload)
    else {
        return Err(invalid("invalid request body", Vec::new()).into());
    };
    let req = Ingest {
        issuer_id,
        invoice_no,
        fy,
        document_date,
        party_id,
        booking_id,
        do_id,
        payload,
        actor,
    };
    let out = api.ingest(req).await.map_err(refused)?;
    let body = json!({"id": out.id, "status": out.status.as_str()});
    Ok((StatusCode::CREATED, Json(body)).into_response())
}

async fn first_current(
    State(api): State<Arc<dyn InvoiceApi>>,
    Extension(auth): Extension<Arc<dyn BridgeAuth>>,
    Path(params): Path<Vec<(String, String)>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    let id = path_id(id_param(&params))?;
    let (obj, actor) = input(&headers, &*auth, &body, Takes::Any)?;
    let mut f = Vec::new();
    let expected = version(obj.get("expected_version"), "expected_version", &mut f);
    checked(f)?;
    let Some(expected) = expected else {
        return Err(invalid("invalid request body", Vec::new()).into());
    };
    let out = api
        .first_current(id, expected, actor)
        .await
        .map_err(refused)?;
    Ok(Json(json!({
        "id": out.id,
        "status": out.status.as_str(),
        "chain_root_id": out.chain_root_id,
    }))
    .into_response())
}

/// `id` is the new invoice. The prompt never binds; a repeat for the pair is 200, same token.
async fn bind_prompt(
    State(api): State<Arc<dyn InvoiceApi>>,
    Extension(auth): Extension<Arc<dyn BridgeAuth>>,
    Path(params): Path<Vec<(String, String)>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    let new_id = path_id(id_param(&params))?;
    let (obj, actor) = input(&headers, &*auth, &body, Takes::Any)?;
    let mut f = Vec::new();
    let old_id = int(&obj, "old_invoice_id", &mut f);
    let old_id = required(old_id, "old_invoice_id", &mut f);
    checked(f)?;
    let Some(old_id) = old_id else {
        return Err(invalid("invalid request body", Vec::new()).into());
    };
    let out = api
        .bind_prompt(old_id, new_id, actor)
        .await
        .map_err(refused)?;
    let status = if out.created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let body = json!({"token": out.token, "prompt": out.prompt});
    Ok((status, Json(body)).into_response())
}

async fn confirm_ui(
    State(api): State<Arc<dyn InvoiceApi>>,
    Extension(auth): Extension<Arc<dyn BridgeAuth>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    let (obj, actor) = input(&headers, &*auth, &body, Takes::Ui)?;
    confirm(&*api, obj, actor, Channel::Ui).await
}

async fn confirm_wa(
    State(api): State<Arc<dyn InvoiceApi>>,
    Extension(auth): Extension<Arc<dyn BridgeAuth>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    let (obj, actor) = input(&headers, &*auth, &body, Takes::Wa)?;
    let msg_claim_key = claim_key(&headers)?;
    confirm(&*api, obj, actor, Channel::Wa { msg_claim_key }).await
}

/// The WA claim key (ADR-038 Q1): `Idempotency-Key`, byte for byte. Missing, empty or not
/// visible ASCII is 422 / 1001; so is an `X-Msg-Id` that is not byte-equal to it.
fn claim_key(headers: &HeaderMap) -> Result<String, Refusal> {
    let bad = |field: &'static str, rule: &'static str| -> Refusal {
        invalid("invalid WA claim key", vec![FieldErr::new(field, rule)]).into()
    };
    let key = headers
        .get("Idempotency-Key")
        .ok_or_else(|| bad("Idempotency-Key", "required"))?
        .as_bytes();
    if key.is_empty() || !key.iter().all(u8::is_ascii_graphic) {
        return Err(bad("Idempotency-Key", "format"));
    }
    if headers.get("X-Msg-Id").is_some_and(|m| m.as_bytes() != key) {
        return Err(bad("X-Msg-Id", "Idempotency-Key"));
    }
    String::from_utf8(key.to_vec()).map_err(|_| bad("Idempotency-Key", "format"))
}

/// Checks the body, then that the token names this exact pair (else 409 / 2023, no confirm call),
/// then makes the one confirm call. A replay of the pair is U2.52's stored first result.
async fn confirm(
    api: &dyn InvoiceApi,
    obj: Map<String, Value>,
    actor: Actor,
    channel: Channel,
) -> Result<Response, Refusal> {
    let mut f = Vec::new();
    let old_id = int(&obj, "old_invoice_id", &mut f);
    let old_id = required(old_id, "old_invoice_id", &mut f);
    let new_id = int(&obj, "new_invoice_id", &mut f);
    let new_id = required(new_id, "new_invoice_id", &mut f);
    let token = text(&obj, "bind_token", &mut f);
    let token = required(token, "bind_token", &mut f);
    let versions = obj.get("expected_versions").and_then(Value::as_object);
    let old_v = version(
        versions.and_then(|v| v.get("old")),
        "expected_versions.old",
        &mut f,
    );
    let new_v = version(
        versions.and_then(|v| v.get("new")),
        "expected_versions.new",
        &mut f,
    );
    // Required by the contract, never used to find the claim (ADR-038 Q1).
    if let Channel::Wa { .. } = channel {
        let claim = int(&obj, "msg_claim_id", &mut f);
        required(claim, "msg_claim_id", &mut f);
    }
    checked(f)?;
    let (Some(old_id), Some(new_id), Some(token), Some(old_v), Some(new_v)) =
        (old_id, new_id, token, old_v, new_v)
    else {
        return Err(invalid("invalid request body", Vec::new()).into());
    };
    if api.token_pair(token.clone()).await.map_err(refused)? != Some((old_id, new_id)) {
        return Err(stale_token());
    }
    let req = Confirm {
        channel,
        old_invoice_id: old_id,
        new_invoice_id: new_id,
        bind_token: token,
        expected_old: old_v,
        expected_new: new_v,
        actor,
    };
    let out = api.confirm(req).await.map_err(refused)?;
    let mut body = json!({"old": out.old.as_str(), "new": out.new.as_str()});
    if let Some(adjust_id) = out.adjust_id {
        body["adjust_id"] = json!(adjust_id);
    }
    Ok(Json(body).into_response())
}

/// The five invoice paths `app.rs` mounts, in full.
pub const PATHS: [&str; 5] = [
    "/v1/invoices",
    "/v1/invoices/confirm",
    "/v1/invoices/{id}/current",
    "/v1/invoices/{id}/bind-prompt",
    "/v1/wa/invoices/confirm",
];

/// Sets the invoice slot to one [`PgInvoiceApi`] from the `Deps` Postgres handle; unset without
/// it. No I/O (the pool is lazy).
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    if let Some(pg) = &deps.pg {
        b.set_invoice(Arc::new(PgInvoiceApi::new(
            pg.clone(),
            deps.clock.clone(),
            deps.ledger.clone(),
        )));
    }
}

/// The invoice router for the slot, nested under `/v1` and not edge-wrapped, or [`PATHS`]
/// answering `edge::unset_slot()` while the slot is unset. `auth` is the api's `bridge_auth`;
/// without one every bearer is refused, so `/wa/invoices/confirm` is 401 (evidence/CR-116).
pub fn routes(api: Option<Arc<dyn InvoiceApi>>, auth: Option<Arc<dyn BridgeAuth>>) -> Router {
    match api {
        Some(api) => {
            let auth = auth.unwrap_or_else(|| Arc::new(NoBridge));
            Router::new().nest("/v1", router(api, auth))
        }
        None => PATHS.iter().fold(Router::new(), |r, path| {
            r.route(path, any(|| async { unset_slot() }))
        }),
    }
}

/// The `BridgeAuth` while the api has none: every bearer is wrong.
struct NoBridge;

impl BridgeAuth for NoBridge {
    fn verify(&self, _token: &str) -> bool {
        false
    }
}

/// The FR-156 token read, the one statement written here: PostgreSQL's random UUID (PG13+).
const TOKEN_READ: &str = "SELECT gen_random_uuid()::text";

/// CR-212 (ADR-051 ruling 6): `sql::OUTBOX_SHEET_MIRROR`, except that it inserts nothing while the
/// latest `features.sheet` setting is the JSON string `"disabled"`; any other or missing value
/// keeps the insert. It runs in the supersede transaction, so a DB error fails it.
const OUTBOX_SHEET_MIRROR_UNLESS_DISABLED: &str = "INSERT INTO outbox (kind, idem_key, payload) SELECT 'invoice_sheet_mirror', $1, $2::jsonb WHERE COALESCE((SELECT value FROM setting WHERE key = 'features.sheet' ORDER BY ver DESC LIMIT 1), 'null'::jsonb) <> '\"disabled\"'::jsonb ON CONFLICT (idem_key) WHERE kind = 'invoice_sheet_mirror' DO NOTHING";

/// `date` type OID, for `document_date` (PostgreSQL `pg_type`).
const DATE_OID: u32 = 1082;

/// The [`InvoiceApi`] over the U2.52 txns on PostgreSQL: one write transaction per call.
#[derive(Clone)]
pub struct PgInvoiceApi {
    pg: Arc<PgDb>,
    clock: Arc<dyn Clock>,
    ledger: Arc<dyn Ledger>,
}

impl PgInvoiceApi {
    /// Transactions on `pg`'s writes pool, events through `ledger` stamped on `clock`.
    pub fn new(pg: Arc<PgDb>, clock: Arc<dyn Clock>, ledger: Arc<dyn Ledger>) -> PgInvoiceApi {
        PgInvoiceApi { pg, clock, ledger }
    }

    /// Begins the call's transaction; the store and the port `Tx` share it.
    async fn open(
        &self,
        source: Source,
        msg_id: Option<String>,
    ) -> Result<(PgInvoiceStore, Box<dyn Tx>), InvoiceError> {
        let conn = Conn::begin(&self.pg).await.map_err(invoice_err)?;
        let store = PgInvoiceStore {
            conn: conn.clone(),
            ledger: self.ledger.clone(),
            clock: self.clock.clone(),
            source,
            msg_id,
            loser: AtomicBool::new(false),
            prompted: AtomicBool::new(false),
        };
        Ok((store, Box::new(PortTx(conn))))
    }
}

impl InvoiceApi for PgInvoiceApi {
    fn ingest(&self, req: Ingest) -> InvFut<Ingested> {
        let api = self.clone();
        Box::pin(async move {
            let (store, mut tx) = api.open(source(&req.actor), None).await?;
            let actor = actor_text(&req.actor);
            let req = IngestRequest {
                issuer_id: req.issuer_id,
                invoice_no: req.invoice_no,
                fy: req.fy,
                document_date: req.document_date,
                party_id: req.party_id,
                booking_id: req.booking_id,
                do_id: req.do_id,
                payload: req.payload,
                actor,
            };
            let out = ingest_txn(&store, &*api.clock, &mut tx, &req).await;
            finish(&store.conn, out).await
        })
    }

    fn first_current(&self, id: i64, expected_version: i32, actor: Actor) -> InvFut<FirstCurrent> {
        let api = self.clone();
        Box::pin(async move {
            let (store, mut tx) = api.open(source(&actor), None).await?;
            let out =
                first_current_txn(&store, &mut tx, id, expected_version, &actor_text(&actor)).await;
            // The loser's 2019 keeps its FR-156 notice: commit, then refuse (txn.md §2).
            if matches!(out, Err(InvoiceError::State(_))) && store.loser.load(Ordering::Relaxed) {
                store.conn.commit().await.map_err(invoice_err)?;
                return out;
            }
            finish(&store.conn, out).await
        })
    }

    fn bind_prompt(
        &self,
        old_invoice_id: i64,
        new_invoice_id: i64,
        actor: Actor,
    ) -> InvFut<Prompted> {
        let api = self.clone();
        Box::pin(async move {
            let (store, mut tx) = api.open(source(&actor), None).await?;
            let out = async {
                let fresh = store.fresh_token().await?;
                prompt_txn(
                    &store,
                    &FreshToken(fresh),
                    &mut tx,
                    old_invoice_id,
                    new_invoice_id,
                    &actor_text(&actor),
                )
                .await
            }
            .await;
            let p = finish(&store.conn, out).await?;
            Ok(Prompted {
                token: p.token,
                prompt: p.prompt,
                created: store.prompted.load(Ordering::Relaxed),
            })
        })
    }

    fn token_pair(&self, token: String) -> InvFut<Option<(i64, i64)>> {
        let api = self.clone();
        Box::pin(async move {
            // A read: no event, so the source is never used.
            let (store, mut tx) = api.open(Source::System, None).await?;
            let out = store
                .share_bind_prompt(&mut tx, &token)
                .await
                .map_err(InvoiceError::from);
            finish(&store.conn, out).await
        })
    }

    fn confirm(&self, req: Confirm) -> InvFut<Confirmed> {
        let api = self.clone();
        Box::pin(async move {
            let (channel, msg_id) = match req.channel {
                Channel::Ui => (ConfirmChannel::Ui, None),
                Channel::Wa { msg_claim_key } => (
                    ConfirmChannel::Wa {
                        msg_claim_key: msg_claim_key.clone(),
                    },
                    Some(msg_claim_key),
                ),
            };
            let (store, mut tx) = api.open(source(&req.actor), msg_id).await?;
            let adjust = PgAdjust {
                conn: store.conn.clone(),
            };
            let req = ConfirmRequest {
                channel,
                old_invoice_id: req.old_invoice_id,
                new_invoice_id: req.new_invoice_id,
                bind_token: Some(req.bind_token),
                expected_old_version: req.expected_old,
                expected_new_version: req.expected_new,
                actor: actor_text(&req.actor),
            };
            let out = confirm_txn(&store, &adjust, &mut tx, &req).await;
            finish(&store.conn, out).await
        })
    }
}

/// FR-2 actor text: `"<user>/<device_id>"` for the UI, the JID for WA.
fn actor_text(actor: &Actor) -> String {
    match actor {
        Actor::Ui { user, device_id } => format!("{user}/{device_id}"),
        Actor::Wa { wa_jid } => wa_jid.clone(),
    }
}

fn source(actor: &Actor) -> Source {
    match actor {
        Actor::Ui { .. } => Source::Ui,
        Actor::Wa { .. } => Source::Wa,
    }
}

/// Commits on `Ok` and rolls back on `Err`. A COMMIT error (a deferred trigger such as T5b) maps
/// like a statement error.
async fn finish<T>(conn: &Conn, out: Result<T, InvoiceError>) -> Result<T, InvoiceError> {
    match out {
        Ok(v) => {
            conn.commit().await.map_err(invoice_err)?;
            Ok(v)
        }
        Err(e) => {
            conn.rollback().await;
            Err(e)
        }
    }
}

/// What a statement did, before it becomes a `StoreError` or an `AdjustStoreError`.
#[allow(clippy::large_enum_variant)] // `Port` carries `toolaah_ports::Error` by value.
enum DbErr {
    Unique,
    Check,
    Raise(String),
    Port(Error),
}

/// 23505, 23514 and P0001 `toolaah:<rule>` by SQLSTATE; anything else is a port error.
fn classify(e: sqlx::Error) -> DbErr {
    if let sqlx::Error::Database(db) = &e {
        match db.code().as_deref() {
            Some("23505") => return DbErr::Unique,
            Some("23514") => return DbErr::Check,
            Some("P0001") => {
                if let Some(rule) = db.message().strip_prefix("toolaah:") {
                    return DbErr::Raise(rule.to_owned());
                }
            }
            _ => {}
        }
    }
    DbErr::Port(port(e))
}

/// The `toolaah-db` code mapping: deadlock and serialization failure retry, `lock_timeout` and a
/// pool acquire timeout are busy, the rest is internal.
fn port(e: sqlx::Error) -> Error {
    let code = match &e {
        sqlx::Error::PoolTimedOut => ErrorCode::Busy,
        sqlx::Error::Database(db) => match db.code().as_deref() {
            Some("40P01" | "40001") => ErrorCode::RetryExhausted,
            Some("55P03") => ErrorCode::Busy,
            _ => ErrorCode::Internal,
        },
        _ => ErrorCode::Internal,
    };
    Error::new(code, format!("db: {e}"))
}

fn internal(detail: &'static str) -> DbErr {
    DbErr::Port(Error::new(ErrorCode::Internal, detail))
}

impl From<DbErr> for StoreError {
    fn from(e: DbErr) -> StoreError {
        match e {
            DbErr::Unique => StoreError::Unique,
            DbErr::Check => StoreError::Check,
            DbErr::Raise(rule) => StoreError::Raise { rule },
            DbErr::Port(e) => StoreError::Port(e),
        }
    }
}

impl From<DbErr> for AdjustStoreError {
    fn from(e: DbErr) -> AdjustStoreError {
        match e {
            DbErr::Unique => AdjustStoreError::Unique,
            DbErr::Check => AdjustStoreError::Check,
            DbErr::Raise(rule) => AdjustStoreError::Raise { rule },
            DbErr::Port(e) => AdjustStoreError::Port(e),
        }
    }
}

/// For the port `Tx` (the ledger's statements): every refusal is internal.
impl From<DbErr> for Error {
    fn from(e: DbErr) -> Error {
        match e {
            DbErr::Port(e) => e,
            DbErr::Unique | DbErr::Check | DbErr::Raise(_) => {
                Error::new(ErrorCode::Internal, "ledger statement refused")
            }
        }
    }
}

fn invoice_err(e: DbErr) -> InvoiceError {
    InvoiceError::from_store(e.into())
}

/// A statement with its parameters bound (sqlx encodes them at bind time).
type Q = Query<'static, Postgres, PgArguments>;

/// The call's one open transaction, shared by the stores and the port `Tx`; `None` once ended.
#[derive(Clone)]
struct Conn(Arc<Mutex<Option<Transaction<'static, Postgres>>>>);

impl Conn {
    async fn begin(pg: &PgDb) -> Result<Conn, DbErr> {
        let tx = pg
            .writes()
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
            .await
            .map_err(classify)?;
        Ok(Conn(Arc::new(Mutex::new(Some(tx)))))
    }

    async fn rows(&self, q: Q) -> Result<Vec<PgRow>, DbErr> {
        let mut g = self.0.lock().await;
        let tx: &mut PgConnection = g.as_mut().ok_or_else(ended)?;
        q.fetch_all(tx).await.map_err(classify)
    }

    async fn row(&self, q: Q) -> Result<Option<PgRow>, DbErr> {
        let mut g = self.0.lock().await;
        let tx: &mut PgConnection = g.as_mut().ok_or_else(ended)?;
        q.fetch_optional(tx).await.map_err(classify)
    }

    async fn exec(&self, q: Q) -> Result<u64, DbErr> {
        let mut g = self.0.lock().await;
        let tx: &mut PgConnection = g.as_mut().ok_or_else(ended)?;
        Ok(q.execute(tx).await.map_err(classify)?.rows_affected())
    }

    /// A statement with no parameters on the simple protocol (`SAVEPOINT`, `ROLLBACK TO`).
    async fn raw(&self, sql: &'static str) -> Result<(), DbErr> {
        let mut g = self.0.lock().await;
        let tx: &mut PgConnection = g.as_mut().ok_or_else(ended)?;
        sqlx::raw_sql(sql).execute(tx).await.map_err(classify)?;
        Ok(())
    }

    async fn commit(&self) -> Result<(), DbErr> {
        let tx = self.0.lock().await.take().ok_or_else(ended)?;
        tx.commit().await.map_err(classify)
    }

    async fn rollback(&self) {
        if let Some(tx) = self.0.lock().await.take() {
            // A failed ROLLBACK closes the connection; nothing of the call was committed.
            let _ = tx.rollback().await;
        }
    }
}

fn ended() -> DbErr {
    internal("invoice txn already ended")
}

/// The port `Tx` over the call's transaction, for the U2.52 txns and `Ledger::append`.
struct PortTx(Conn);

fn bind(mut q: Q, params: &[Param]) -> Q {
    for p in params {
        q = match p {
            Param::I64(v) => q.bind(*v),
            Param::Text(v) => q.bind(v.as_ref()),
            Param::Bool(v) => q.bind(*v),
        };
    }
    q
}

// Written out as the `async_trait` expansion: `async-trait` is only a dev-dependency here.
impl Tx for PortTx {
    fn commit<'async_trait>(
        self: Box<Self>,
    ) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'async_trait>>
    where
        Self: 'async_trait,
    {
        Box::pin(async move { Ok(self.0.commit().await?) })
    }

    fn execute<'life0, 'life1, 'async_trait>(
        &'life0 mut self,
        sql: &'static str,
        params: &'life1 [Param],
    ) -> Pin<Box<dyn Future<Output = Result<u64, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let q = bind(sqlx::query(sql), params);
        Box::pin(async move { Ok(self.0.exec(q).await?) })
    }

    fn fetch_i64<'life0, 'life1, 'async_trait>(
        &'life0 mut self,
        sql: &'static str,
        params: &'life1 [Param],
    ) -> Pin<Box<dyn Future<Output = Result<Option<i64>, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let q = bind(sqlx::query(sql), params);
        Box::pin(async move {
            match self.0.row(q).await? {
                Some(row) => Ok(Some(col(&row, 0)?)),
                None => Ok(None),
            }
        })
    }
}

/// Column `i` of `row`.
fn col<'r, T, I>(row: &'r PgRow, i: I) -> Result<T, DbErr>
where
    T: sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>,
    I: sqlx::ColumnIndex<PgRow>,
{
    row.try_get(i).map_err(classify)
}

/// `payload` as JSON; SQL NULL is `Value::Null`. Binary `jsonb` is a version byte (1), then text.
fn payload(row: &PgRow) -> Result<Value, DbErr> {
    let raw = row.try_get_raw("payload").map_err(classify)?;
    if raw.is_null() {
        return Ok(Value::Null);
    }
    let binary = raw.format() == PgValueFormat::Binary;
    let bytes = raw
        .as_bytes()
        .map_err(|_| internal("invoice payload unreadable"))?;
    let text = match bytes.split_first() {
        Some((1, json)) if binary => json,
        _ if binary => return Err(internal("invoice payload: unknown jsonb version")),
        _ => bytes,
    };
    serde_json::from_slice(text).map_err(|_| internal("invoice payload is not JSON"))
}

/// A locked or shared invoice row. `net_paise` is `payload.net_paise`; when it is not an integer,
/// `strict` (the confirm pair lock) fails closed with a CHECK (2020) and otherwise it reads as 0.
/// `sheet_posted` is `payload.sheet_posted == true`.
fn invoice_row(row: &PgRow, strict: bool) -> Result<InvoiceRow, DbErr> {
    let status = match col::<String, _>(row, "status")?.as_str() {
        "RECEIVED" => InvoiceStatus::Received,
        "CURRENT" => InvoiceStatus::Current,
        "SUPERSEDED" => InvoiceStatus::Superseded,
        _ => return Err(internal("unknown invoice status")),
    };
    let payload = payload(row)?;
    let net_paise = match payload.get("net_paise").and_then(Value::as_i64) {
        Some(net) => net,
        None if strict => return Err(DbErr::Check),
        None => 0,
    };
    Ok(InvoiceRow {
        id: col(row, "id")?,
        status,
        version: col(row, "version")?,
        invoice_no: col(row, "invoice_no")?,
        booking_id: col(row, "booking_id")?,
        chain_root_id: col(row, "chain_root_id")?,
        supersedes_id: col(row, "supersedes_id")?,
        net_paise,
        sheet_posted: payload.get("sheet_posted") == Some(&Value::Bool(true)),
        do_id: col(row, "do_id")?,
    })
}

/// A PostgreSQL `date` parameter: days since 2000-01-01, binary.
struct PgDate(i32);

impl PgDate {
    /// `d` as days since 2000-01-01 (civil-from-days inverse, proleptic Gregorian).
    fn of(d: IstDate) -> Result<PgDate, DbErr> {
        let y = i64::from(d.year) - i64::from(d.month <= 2);
        let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
        let mp = (i64::from(d.month) + 9) % 12;
        let doy = (153 * mp + 2) / 5 + i64::from(d.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        // 719_468 days from 0000-03-01 to 1970-01-01, then 10_957 to 2000-01-01.
        let days = era * 146_097 + doe - 719_468 - 10_957;
        i32::try_from(days).map(PgDate).map_err(|_| DbErr::Check)
    }
}

impl sqlx::Type<Postgres> for PgDate {
    fn type_info() -> PgTypeInfo {
        PgTypeInfo::with_oid(Oid(DATE_OID))
    }
}

impl sqlx::Encode<'_, Postgres> for PgDate {
    fn encode_by_ref(&self, buf: &mut PgArgumentBuffer) -> Result<IsNull, BoxDynError> {
        self.0.encode_by_ref(buf)
    }
}

/// The LKS outbox payload: `kind` plus the notice's fields.
fn lks_payload(notice: &LksNotice) -> String {
    match notice {
        LksNotice::BindNeeded { invoice_id } => {
            json!({"kind": "invoice_bind_needed", "invoice_id": invoice_id})
        }
        LksNotice::Prompt {
            token,
            old_invoice_id,
            new_invoice_id,
            text,
        } => json!({
            "kind": "invoice_bind_prompt",
            "token": token,
            "old_invoice_id": old_invoice_id,
            "new_invoice_id": new_invoice_id,
            "text": text,
        }),
        LksNotice::Superseded {
            old_invoice_id,
            new_invoice_id,
        } => json!({
            "kind": "invoice_superseded",
            "old_invoice_id": old_invoice_id,
            "new_invoice_id": new_invoice_id,
        }),
    }
    .to_string()
}

/// The invoice store of one call, on its transaction.
struct PgInvoiceStore {
    conn: Conn,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
    /// The request actor's channel, for every event.
    source: Source,
    /// The WA claim key on the WA confirm, for every event.
    msg_id: Option<String>,
    /// `rollback_first_current` ran: the first-CURRENT loser.
    loser: AtomicBool,
    /// `insert_bind_prompt` inserted the token row.
    prompted: AtomicBool,
}

impl PgInvoiceStore {
    /// A fresh FR-156 token from [`TOKEN_READ`], in this call's transaction.
    async fn fresh_token(&self) -> Result<String, InvoiceError> {
        let row = self.conn.row(sqlx::query(TOKEN_READ)).await;
        match row.map_err(invoice_err)? {
            Some(row) => col(&row, 0).map_err(invoice_err),
            None => Err(invoice_err(internal("gen_random_uuid returned no row"))),
        }
    }
}

impl InvoiceStore for PgInvoiceStore {
    async fn read_invoices(
        &self,
        _tx: &mut Box<dyn Tx>,
        ids: &[i64],
    ) -> Result<Vec<InvoiceHead>, StoreError> {
        let rows = self
            .conn
            .rows(sqlx::query(sql::INVOICE_READ).bind(ids))
            .await?;
        let head = |r: &PgRow| -> Result<InvoiceHead, DbErr> {
            Ok(InvoiceHead {
                id: col(r, "id")?,
                booking_id: col(r, "booking_id")?,
                invoice_no: col(r, "invoice_no")?,
            })
        };
        Ok(rows.iter().map(head).collect::<Result<_, _>>()?)
    }

    async fn lock_trades(&self, _tx: &mut Box<dyn Tx>, ids: &[i64]) -> Result<(), StoreError> {
        self.conn
            .rows(sqlx::query(sql::TRADE_SHARE).bind(ids))
            .await?;
        Ok(())
    }

    async fn insert_received(
        &self,
        _tx: &mut Box<dyn Tx>,
        req: &IngestRequest,
        fy: &str,
    ) -> Result<i64, StoreError> {
        let date = req.document_date.map(PgDate::of).transpose()?;
        let q = sqlx::query(sql::INVOICE_INSERT)
            .bind(req.issuer_id)
            .bind(req.invoice_no.as_str())
            .bind(fy)
            .bind(req.party_id)
            .bind(req.booking_id)
            .bind(req.do_id)
            .bind(date)
            .bind(req.payload.as_str());
        match self.conn.row(q).await? {
            Some(row) => Ok(col(&row, 0)?),
            None => Err(internal("invoice INSERT returned no id").into()),
        }
    }

    async fn insert_bars(
        &self,
        _tx: &mut Box<dyn Tx>,
        invoice_id: i64,
        payload: &str,
    ) -> Result<u64, StoreError> {
        let q = sqlx::query(sql::INVOICE_BAR_INSERT)
            .bind(invoice_id)
            .bind(payload);
        Ok(self.conn.exec(q).await?)
    }

    async fn lock_received(
        &self,
        _tx: &mut Box<dyn Tx>,
        id: i64,
    ) -> Result<Option<InvoiceRow>, StoreError> {
        let row = self
            .conn
            .row(sqlx::query(sql::INVOICE_LOCK_RECEIVED).bind(id))
            .await?;
        Ok(row.map(|r| invoice_row(&r, false)).transpose()?)
    }

    async fn savepoint_first_current(&self, _tx: &mut Box<dyn Tx>) -> Result<(), StoreError> {
        Ok(self.conn.raw(sql::SAVEPOINT_FIRST_CURRENT).await?)
    }

    async fn cas_first_current(
        &self,
        _tx: &mut Box<dyn Tx>,
        id: i64,
        expected_version: i32,
    ) -> Result<u64, StoreError> {
        let q = sqlx::query(sql::INVOICE_FIRST_CURRENT_CAS)
            .bind(id)
            .bind(expected_version);
        Ok(self.conn.exec(q).await?)
    }

    async fn rollback_first_current(&self, _tx: &mut Box<dyn Tx>) -> Result<(), StoreError> {
        self.conn.raw(sql::ROLLBACK_FIRST_CURRENT).await?;
        self.loser.store(true, Ordering::Relaxed);
        Ok(())
    }

    async fn enqueue_lks(
        &self,
        _tx: &mut Box<dyn Tx>,
        notice: &LksNotice,
    ) -> Result<(), StoreError> {
        let q = sqlx::query(sql::OUTBOX_NOTIFY_LKS).bind(lks_payload(notice));
        self.conn.exec(q).await?;
        Ok(())
    }

    async fn append_events(
        &self,
        tx: &mut Box<dyn Tx>,
        events: &[InvoiceEvent],
    ) -> Result<(), StoreError> {
        self.conn.row(sqlx::query(sql::LEDGER_HEAD)).await?;
        for e in events {
            let mut event = NewEvent::new(
                self.clock.now_utc(),
                e.actor.as_str(),
                self.source,
                e.action,
                e.object_type,
                e.object_id.as_str(),
                Version::INITIAL,
            );
            event.msg_id = self.msg_id.clone();
            self.ledger
                .append(tx, event)
                .await
                .map_err(StoreError::Port)?;
        }
        Ok(())
    }

    async fn lock_msg_claim(&self, _tx: &mut Box<dyn Tx>, key: &str) -> Result<bool, StoreError> {
        let row = self
            .conn
            .row(sqlx::query(sql::MSG_CLAIM_LOCK).bind(key))
            .await?;
        Ok(row.is_some())
    }

    async fn lock_pair(
        &self,
        _tx: &mut Box<dyn Tx>,
        low: i64,
        high: i64,
    ) -> Result<Vec<InvoiceRow>, StoreError> {
        let q = sqlx::query(sql::INVOICE_LOCK_PAIR).bind(low).bind(high);
        let rows = self.conn.rows(q).await?;
        Ok(rows
            .iter()
            .map(|r| invoice_row(r, true))
            .collect::<Result<_, _>>()?)
    }

    async fn share_bind_prompt(
        &self,
        _tx: &mut Box<dyn Tx>,
        token: &str,
    ) -> Result<Option<(i64, i64)>, StoreError> {
        let row = self
            .conn
            .row(sqlx::query(sql::BIND_PROMPT_SHARE).bind(token))
            .await?;
        let pair = |r: PgRow| -> Result<(i64, i64), DbErr> {
            Ok((col(&r, "old_invoice_id")?, col(&r, "new_invoice_id")?))
        };
        Ok(row.map(pair).transpose()?)
    }

    async fn do_current_rev(
        &self,
        _tx: &mut Box<dyn Tx>,
        do_id: i64,
    ) -> Result<Option<i16>, StoreError> {
        let row = self
            .conn
            .row(sqlx::query(sql::DO_CURRENT_REV).bind(do_id))
            .await?;
        Ok(row.map(|r| col(&r, 0)).transpose()?)
    }

    async fn cas_supersede_old(
        &self,
        _tx: &mut Box<dyn Tx>,
        old_id: i64,
        new_id: i64,
        expected_version: i32,
    ) -> Result<u64, StoreError> {
        let q = sqlx::query(sql::INVOICE_SUPERSEDE_OLD_CAS)
            .bind(old_id)
            .bind(new_id)
            .bind(expected_version);
        Ok(self.conn.exec(q).await?)
    }

    async fn cas_current_new(
        &self,
        _tx: &mut Box<dyn Tx>,
        new_id: i64,
        old_id: i64,
        chain_root_id: i64,
        expected_version: i32,
    ) -> Result<u64, StoreError> {
        let q = sqlx::query(sql::INVOICE_CURRENT_NEW_CAS)
            .bind(new_id)
            .bind(old_id)
            .bind(chain_root_id)
            .bind(expected_version);
        Ok(self.conn.exec(q).await?)
    }

    async fn share_settlements(
        &self,
        _tx: &mut Box<dyn Tx>,
        trade_ids: &[i64],
    ) -> Result<(), StoreError> {
        let q = sqlx::query(sql::SETTLEMENT_SHARE).bind(trade_ids);
        self.conn.rows(q).await?;
        Ok(())
    }

    async fn enqueue_sheet_mirror(
        &self,
        _tx: &mut Box<dyn Tx>,
        idem_key: &str,
        old_id: i64,
        new_id: i64,
    ) -> Result<(), StoreError> {
        let payload = json!({"old_invoice_id": old_id, "new_invoice_id": new_id}).to_string();
        let q = sqlx::query(OUTBOX_SHEET_MIRROR_UNLESS_DISABLED)
            .bind(idem_key)
            .bind(payload);
        self.conn.exec(q).await?;
        Ok(())
    }

    async fn share_received(
        &self,
        _tx: &mut Box<dyn Tx>,
        id: i64,
    ) -> Result<Option<InvoiceRow>, StoreError> {
        let row = self
            .conn
            .row(sqlx::query(sql::INVOICE_SHARE_RECEIVED).bind(id))
            .await?;
        Ok(row.map(|r| invoice_row(&r, false)).transpose()?)
    }

    async fn insert_bind_prompt(
        &self,
        _tx: &mut Box<dyn Tx>,
        token: &str,
        old_id: i64,
        new_id: i64,
    ) -> Result<Option<String>, StoreError> {
        let q = sqlx::query(sql::BIND_PROMPT_INSERT)
            .bind(token)
            .bind(old_id)
            .bind(new_id);
        let token = match self.conn.row(q).await? {
            Some(row) => Some(col::<String, _>(&row, 0)?),
            None => None,
        };
        self.prompted.store(token.is_some(), Ordering::Relaxed);
        Ok(token)
    }

    async fn read_bind_token(
        &self,
        _tx: &mut Box<dyn Tx>,
        old_id: i64,
        new_id: i64,
    ) -> Result<Option<String>, StoreError> {
        let q = sqlx::query(sql::BIND_PROMPT_READ_TOKEN)
            .bind(old_id)
            .bind(new_id);
        let row = self.conn.row(q).await?;
        Ok(row.map(|r| col(&r, 0)).transpose()?)
    }
}

/// The FR-156 token read for this call.
struct FreshToken(String);

impl TokenSource for FreshToken {
    fn token(&self) -> String {
        self.0.clone()
    }
}

/// The toolaah-notes DN adjust store on the call's transaction, and the `InvoiceAdjust` bridge.
struct PgAdjust {
    conn: Conn,
}

impl AdjustStore for PgAdjust {
    async fn read_adjust(
        &self,
        _tx: &mut Box<dyn Tx>,
        old_invoice_id: i64,
        new_invoice_id: i64,
    ) -> Result<Option<AdjustRow>, AdjustStoreError> {
        let q = sqlx::query(ADJUST_READ)
            .bind(old_invoice_id)
            .bind(new_invoice_id);
        let adjust = |r: PgRow| -> Result<AdjustRow, DbErr> {
            Ok(AdjustRow {
                id: col(&r, "id")?,
                delta_paise: col(&r, "delta_paise")?,
            })
        };
        Ok(self.conn.row(q).await?.map(adjust).transpose()?)
    }

    async fn lock_issued_dns(
        &self,
        _tx: &mut Box<dyn Tx>,
        old_invoice_id: i64,
    ) -> Result<Vec<i64>, AdjustStoreError> {
        let rows = self
            .conn
            .rows(sqlx::query(NOTE_LOCK_BY_REF).bind(old_invoice_id))
            .await?;
        Ok(rows.iter().map(|r| col(r, 0)).collect::<Result<_, _>>()?)
    }

    async fn mark_adjusted(
        &self,
        _tx: &mut Box<dyn Tx>,
        note_ids: &[i64],
        adjusted_in_invoice_id: i64,
    ) -> Result<u64, AdjustStoreError> {
        let q = sqlx::query(NOTE_ADJUST)
            .bind(adjusted_in_invoice_id)
            .bind(note_ids);
        Ok(self.conn.exec(q).await?)
    }

    async fn insert_adjust(
        &self,
        _tx: &mut Box<dyn Tx>,
        req: &AdjustRequest,
        delta_paise: i64,
    ) -> Result<Option<i64>, AdjustStoreError> {
        let q = sqlx::query(ADJUST_INSERT)
            .bind(req.old_invoice_id)
            .bind(req.new_invoice_id)
            .bind(delta_paise)
            .bind(req.actor.as_str());
        Ok(self.conn.row(q).await?.map(|r| col(&r, 0)).transpose()?)
    }
}

impl InvoiceAdjust for PgAdjust {
    async fn adjust(&self, tx: &mut Box<dyn Tx>, input: &AdjustInput) -> Result<i64, InvoiceError> {
        let req = AdjustRequest {
            old_invoice_id: input.old_invoice_id,
            new_invoice_id: input.new_invoice_id,
            old_net_paise: input.old_net_paise,
            new_net_paise: input.new_net_paise,
            actor: input.actor.clone(),
        };
        invoice_adjust::adjust(self, tx, &req)
            .await
            .map(|a| a.adjust_id)
            .map_err(adjust_err)
    }

    async fn existing(
        &self,
        tx: &mut Box<dyn Tx>,
        old_invoice_id: i64,
        new_invoice_id: i64,
    ) -> Result<Option<i64>, InvoiceError> {
        invoice_adjust::existing(self, tx, old_invoice_id, new_invoice_id)
            .await
            .map(|row| row.map(|r| r.id))
            .map_err(adjust_err)
    }
}

fn adjust_err(e: AdjustError) -> InvoiceError {
    match e {
        AdjustError::State(d) => InvoiceError::State(d),
        AdjustError::Check(d) => InvoiceError::Check(d),
        AdjustError::GuardTripped { rule } => InvoiceError::GuardTripped { rule },
        AdjustError::Port(e) => InvoiceError::Port(e),
    }
}
