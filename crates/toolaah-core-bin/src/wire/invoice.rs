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

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::Extension;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Map, Value, json};
use toolaah_api::edge::Problem;
use toolaah_api::routes::wa::BridgeAuth;
use toolaah_clock::IstDate;
use toolaah_docs::invoice::{Confirmed, FirstCurrent, Ingested, InvoiceError};
use toolaah_ports::{Error, ErrorCode, FieldErr};

use super::contacts::{authorize, invalid, object};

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

/// Which confirm route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Channel {
    Ui,
    Wa { msg_claim_id: i64 },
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
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    let id = path_id(&id)?;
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
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    let new_id = path_id(&id)?;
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
    confirm(&*api, obj, actor, Takes::Ui).await
}

async fn confirm_wa(
    State(api): State<Arc<dyn InvoiceApi>>,
    Extension(auth): Extension<Arc<dyn BridgeAuth>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    let (obj, actor) = input(&headers, &*auth, &body, Takes::Wa)?;
    confirm(&*api, obj, actor, Takes::Wa).await
}

/// Checks the body, then that the token names this exact pair (else 409 / 2023, no confirm call),
/// then makes the one confirm call. A replay of the pair is U2.52's stored first result.
async fn confirm(
    api: &dyn InvoiceApi,
    obj: Map<String, Value>,
    actor: Actor,
    takes: Takes,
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
    let channel = match takes {
        Takes::Wa => {
            let claim = int(&obj, "msg_claim_id", &mut f);
            required(claim, "msg_claim_id", &mut f).map(|msg_claim_id| Channel::Wa { msg_claim_id })
        }
        _ => Some(Channel::Ui),
    };
    checked(f)?;
    let (Some(old_id), Some(new_id), Some(token), Some(old_v), Some(new_v), Some(channel)) =
        (old_id, new_id, token, old_v, new_v, channel)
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
