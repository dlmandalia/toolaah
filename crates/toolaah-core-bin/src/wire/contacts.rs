//! ORDER: 70
//! Wires `GET`/`POST`/`PATCH`/`DELETE /v1/parties/{id}/contacts` and
//! `PATCH /v1/parties/{id}/send-switch` (U2.45; 04-lld/06-delta-v032-data.md §4; paths/contacts.yaml;
//! FR-74, FR-75, FR-132).
//!
//! Each handler checks the request, then makes one call into the U2.40 `ContactsCore` or
//! `SendSwitchCore`; validation, the `(party_id, number)` duplicate and the version bump stay there.
//! Saving a contact never touches the switch. Auth (core-v1.yaml `Access`): `X-Source` is required,
//! `X-Source: wa` needs the bridge bearer and any wrong bearer is 401 / 1005, all before the core is
//! called. The actor is the `X-Actor` header, never a body field.
//!
//! - **Slot (CR-201).** `wire` builds [`Cores`] (`ContactsCore` over `PgContactStore` and
//!   `SendSwitchCore` over `PgSendSwitchStore`, both on the `PgDb` write pool) from the `Deps`
//!   Postgres handle and sets the `AppState` contacts slot; no handle (or no `postgres` feature)
//!   leaves it unset. No I/O at wire time.
//! - **Mount (CR-201).** `app.rs` step 10 serves [`routes`] at every [`PATHS`] entry inside its own
//!   `edge::wrap`; an unset slot answers `edge::unset_slot()` (503 `3004`) after the same bearer
//!   check. The auth is always the deny-all bridge auth, so `X-Source: wa` and any `Authorization`
//!   are 401 / 1005 until the secrets loader lands.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::header::{AUTHORIZATION, ETAG, IF_MATCH};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch};
use axum::{Json, Router};
use serde_json::{Map, Value, json};
use toolaah_api::edge::Problem;
use toolaah_api::routes::wa::BridgeAuth;
use toolaah_party::contacts::{Contact, ContactId, ContactStore, ContactsCore, NewContact};
#[cfg(feature = "postgres")]
use toolaah_party::pg::{PgContactStore, PgSendSwitchStore};
use toolaah_party::send_switch::{SendSwitch, SendSwitchCore, SendSwitchStore};
use toolaah_ports::{Error, ErrorCode, FieldErr, Source, WriteCtx};
use toolaah_types::{PartyId, Version};

use crate::state::{Deps, StateBuilder};

/// Contacts path.
pub const CONTACTS: &str = "/v1/parties/{id}/contacts";
/// Send-switch path.
pub const SEND_SWITCH: &str = "/v1/parties/{id}/send-switch";
/// Every path [`router`] serves; `app.rs` step 10 mounts each one.
pub const PATHS: [&str; 2] = [CONTACTS, SEND_SWITCH];

/// The process's contacts and send-switch cores over the Postgres stores (CR-201).
#[cfg(feature = "postgres")]
pub struct Cores {
    /// FR-74 / FR-75 contacts.
    pub contacts: Arc<ContactsCore<PgContactStore>>,
    /// FR-132 send switch.
    pub switch: Arc<SendSwitchCore<PgSendSwitchStore>>,
}
/// Without the `postgres` feature there are no stores, so the slot is never set.
#[cfg(not(feature = "postgres"))]
pub type Cores = std::convert::Infallible;

/// Sets the contacts slot from the `Deps` Postgres handle; unset without it. No I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    #[cfg(feature = "postgres")]
    if let Some(pg) = &deps.pg {
        b.set_contacts(Arc::new(Cores {
            contacts: Arc::new(ContactsCore::new(PgContactStore::new(pg.writes().clone()))),
            switch: Arc::new(SendSwitchCore::new(PgSendSwitchStore::new(
                pg.writes().clone(),
            ))),
        }));
    }
    #[cfg(not(feature = "postgres"))]
    let _ = (b, deps);
}

/// The contacts router for the slot, not edge-wrapped: [`router`] over the slot's cores, or every
/// method [`router`] serves answering `edge::unset_slot()` after the bearer check while it is unset.
pub fn routes(cores: Option<Arc<Cores>>, auth: Arc<dyn BridgeAuth>) -> Router {
    match cores {
        #[cfg(feature = "postgres")]
        Some(cores) => router(cores.contacts.clone(), cores.switch.clone(), auth),
        _ => {
            let unset = move |headers: HeaderMap| {
                let auth = auth.clone();
                async move {
                    match authorize(&headers, &*auth) {
                        Ok(()) => toolaah_api::edge::unset_slot(),
                        Err(p) => p.into_response(),
                    }
                }
            };
            Router::new()
                .route(
                    CONTACTS,
                    get(unset.clone())
                        .post(unset.clone())
                        .patch(unset.clone())
                        .delete(unset.clone()),
                )
                .route(SEND_SWITCH, patch(unset))
        }
    }
}

struct Ctx<C, W> {
    contacts: Arc<ContactsCore<C>>,
    switch: Arc<SendSwitchCore<W>>,
    auth: Arc<dyn BridgeAuth>,
}

impl<C, W> Clone for Ctx<C, W> {
    fn clone(&self) -> Self {
        Ctx {
            contacts: self.contacts.clone(),
            switch: self.switch.clone(),
            auth: self.auth.clone(),
        }
    }
}

/// A router with only [`CONTACTS`] (`GET`, `POST`, `PATCH`, `DELETE`) and [`SEND_SWITCH`] (`PATCH`).
pub fn router<C, W>(
    contacts: Arc<ContactsCore<C>>,
    switch: Arc<SendSwitchCore<W>>,
    auth: Arc<dyn BridgeAuth>,
) -> Router
where
    C: ContactStore + 'static,
    W: SendSwitchStore + 'static,
{
    Router::new()
        .route(
            CONTACTS,
            get(list::<C, W>)
                .post(add::<C, W>)
                .patch(edit::<C, W>)
                .delete(remove::<C, W>),
        )
        .route(SEND_SWITCH, patch(set_switch::<C, W>))
        .with_state(Ctx {
            contacts,
            switch,
            auth,
        })
}

async fn list<C: ContactStore, W: SendSwitchStore>(
    State(s): State<Ctx<C, W>>,
    Path(params): Path<Vec<(String, String)>>,
    headers: HeaderMap,
) -> Result<Response, Problem> {
    authorize(&headers, &*s.auth)?;
    write_ctx(&headers, false)?;
    let party = party_id(id_param(&params))?;
    let rows: Vec<Value> = s.contacts.list(party).await?.iter().map(contact).collect();
    Ok(Json(Value::Array(rows)).into_response())
}

async fn add<C: ContactStore, W: SendSwitchStore>(
    State(s): State<Ctx<C, W>>,
    Path(params): Path<Vec<(String, String)>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Problem> {
    authorize(&headers, &*s.auth)?;
    let ctx = write_ctx(&headers, true)?;
    let party = party_id(id_param(&params))?;
    let obj = object(&body)?;
    let mut fields = Vec::new();
    let number = text(&obj, "number", &mut fields);
    let nickname = text(&obj, "nickname", &mut fields);
    let source_msg_id = text(&obj, "source_msg_id", &mut fields);
    if number.is_none() {
        fields.push(FieldErr::new("number", "required"));
    }
    let (Some(number), true) = (number, fields.is_empty()) else {
        return Err(invalid("invalid contact", fields));
    };
    let body = NewContact {
        number,
        nickname: nickname.unwrap_or_default(),
        source_msg_id: source_msg_id.unwrap_or_default(),
    };
    let saved = s.contacts.add(&ctx, party, body).await?;
    Ok((StatusCode::CREATED, Json(contact(&saved))).into_response())
}

async fn edit<C: ContactStore, W: SendSwitchStore>(
    State(s): State<Ctx<C, W>>,
    Path(params): Path<Vec<(String, String)>>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Problem> {
    authorize(&headers, &*s.auth)?;
    if_match(&headers)?;
    let ctx = write_ctx(&headers, true)?;
    let party = party_id(id_param(&params))?;
    let contact_id = contact_id(query.as_deref())?;
    let obj = object(&body)?;
    let mut fields = Vec::new();
    // `ContactsCore` edits the nickname only (evidence/U2.45/defects.md).
    if obj.contains_key("number") {
        fields.push(FieldErr::new("number", "read_only"));
    }
    let nickname = text(&obj, "nickname", &mut fields);
    if nickname.is_none() {
        fields.push(FieldErr::new("nickname", "required"));
    }
    let (Some(nickname), true) = (nickname, fields.is_empty()) else {
        return Err(invalid("invalid contact edit", fields));
    };
    let saved = s
        .contacts
        .set_nickname(&ctx, party, contact_id, nickname)
        .await?;
    Ok(Json(contact(&saved)).into_response())
}

async fn remove<C: ContactStore, W: SendSwitchStore>(
    State(s): State<Ctx<C, W>>,
    Path(params): Path<Vec<(String, String)>>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Result<Response, Problem> {
    authorize(&headers, &*s.auth)?;
    let ctx = write_ctx(&headers, false)?;
    let party = party_id(id_param(&params))?;
    let contact_id = contact_id(query.as_deref())?;
    s.contacts.remove(&ctx, party, contact_id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// 409 / 2001 when `If-Match` is not the current switch version; `SendSwitchCore::set` does the CAS.
async fn set_switch<C: ContactStore, W: SendSwitchStore>(
    State(s): State<Ctx<C, W>>,
    Path(params): Path<Vec<(String, String)>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Problem> {
    authorize(&headers, &*s.auth)?;
    let expected = if_match(&headers)?;
    let ctx = write_ctx(&headers, true)?;
    let party = party_id(id_param(&params))?;
    let Some(on) = object(&body)?.get("on").and_then(Value::as_bool) else {
        return Err(invalid(
            "invalid send switch",
            vec![FieldErr::new("on", "boolean")],
        ));
    };
    if s.switch.get(party).await?.version != expected {
        return Err(Error::new(
            ErrorCode::VersionStale,
            "If-Match is not the current version",
        )
        .into());
    }
    let saved: SendSwitch = s.switch.set(&ctx, party, on).await?;
    let body = json!({
        "party_id": saved.party_id.get(),
        "send_on": saved.send_on,
        "version": saved.version.get(),
    });
    Ok(with_etag(Json(body).into_response(), saved.version))
}

/// `{id, party_id, number, nickname, source_msg_id}` (paths/contacts.yaml; no `at` in U2.40).
fn contact(c: &Contact) -> Value {
    json!({
        "id": c.id.get(),
        "party_id": c.party_id.get(),
        "number": c.number,
        "nickname": c.nickname,
        "source_msg_id": c.source_msg_id,
    })
}

/// The route's `{id}`. Mounted by `app.rs` (`route_service` at the full path, CR-201), the outer
/// route's `{id}` comes first and this router's own last, so the last one is taken.
fn id_param(params: &[(String, String)]) -> &str {
    params
        .iter()
        .rev()
        .find(|(k, _)| k == "id")
        .map_or("", |(_, v)| v.as_str())
}

fn party_id(raw: &str) -> Result<PartyId, Problem> {
    raw.parse()
        .map(PartyId::new)
        .map_err(|_| invalid("invalid party id", vec![FieldErr::new("id", "integer")]))
}

/// `?contact_id=<int>` (paths/contacts.yaml).
fn contact_id(query: Option<&str>) -> Result<ContactId, Problem> {
    query
        .into_iter()
        .flat_map(|q| q.split('&'))
        .find_map(|pair| pair.strip_prefix("contact_id="))
        .and_then(|v| v.parse().ok())
        .map(ContactId::new)
        .ok_or_else(|| {
            invalid(
                "invalid contact id",
                vec![FieldErr::new("contact_id", "integer")],
            )
        })
}

/// An optional string field; any other JSON type is a `string` error.
fn text(
    obj: &Map<String, Value>,
    name: &'static str,
    fields: &mut Vec<FieldErr>,
) -> Option<String> {
    match obj.get(name) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => {
            fields.push(FieldErr::new(name, "string"));
            None
        }
    }
}

/// 401 / 1005 when `X-Source: wa` has no valid bridge bearer, or any `Authorization` presented is
/// not a valid bridge bearer (core-v1.yaml `Access`).
pub(crate) fn authorize(headers: &HeaderMap, auth: &dyn BridgeAuth) -> Result<(), Problem> {
    let presented = headers.get(AUTHORIZATION);
    let token = presented
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim())
        .filter(|token| !token.is_empty());
    let wa = headers
        .get("X-Source")
        .is_some_and(|v| v.as_bytes() == b"wa");
    let ok = match token {
        Some(token) => auth.verify(token),
        None => presented.is_none() && !wa,
    };
    if ok {
        Ok(())
    } else {
        Err(Error::new(ErrorCode::Unauthorized, "bridge bearer missing or wrong").into())
    }
}

/// `WriteCtx` from `X-Source` (required), `X-Actor` and `X-Msg-Id`; with `idem`, `Idempotency-Key`
/// is required too. 422 / 1001 lists every bad header.
pub(crate) fn write_ctx(headers: &HeaderMap, idem: bool) -> Result<WriteCtx, Problem> {
    let mut fields = Vec::new();
    let header = |name: &'static str, fields: &mut Vec<FieldErr>| match headers.get(name) {
        Some(v) => match v.to_str() {
            Ok(text) => Some(text),
            Err(_) => {
                fields.push(FieldErr::new(name, "type"));
                None
            }
        },
        None => None,
    };
    if idem && header("Idempotency-Key", &mut fields).is_none_or(str::is_empty) {
        fields.push(FieldErr::new("Idempotency-Key", "required"));
    }
    let source = match header("X-Source", &mut fields) {
        Some("ui") => Some(Source::Ui),
        Some("wa") => Some(Source::Wa),
        Some(_) => {
            fields.push(FieldErr::new("X-Source", "enum"));
            None
        }
        None => {
            if !headers.contains_key("X-Source") {
                fields.push(FieldErr::new("X-Source", "required"));
            }
            None
        }
    };
    let actor = header("X-Actor", &mut fields).map(str::to_owned);
    let msg_id = header("X-Msg-Id", &mut fields).map(str::to_owned);
    let (Some(source), true) = (source, fields.is_empty()) else {
        return Err(invalid("invalid request headers", fields));
    };
    let actor = actor.unwrap_or_else(|| if source == Source::Ui { "ui" } else { "" }.to_owned());
    let mut ctx = WriteCtx::new(source, actor);
    ctx.msg_id = msg_id;
    Ok(ctx)
}

/// `If-Match: <version>`: 428 / 1006 when missing, 422 / 1001 when not an integer.
pub(crate) fn if_match(headers: &HeaderMap) -> Result<Version, Problem> {
    let Some(value) = headers.get(IF_MATCH) else {
        return Err(Error::new(ErrorCode::PreconditionRequired, "If-Match is required").into());
    };
    value
        .to_str()
        .ok()
        .and_then(|v| v.trim().trim_matches('"').parse().ok())
        .map(Version::new)
        .ok_or_else(|| {
            invalid(
                "invalid If-Match",
                vec![FieldErr::new("If-Match", "integer")],
            )
        })
}

/// The body as a JSON object; anything else is 422 / 1001 on `body`.
pub(crate) fn object(body: &Bytes) -> Result<Map<String, Value>, Problem> {
    match serde_json::from_slice(body) {
        Ok(Value::Object(obj)) => Ok(obj),
        _ => Err(invalid(
            "body must be a JSON object",
            vec![FieldErr::new("body", "json_object")],
        )),
    }
}

/// `ETag: <version>` on `res`.
pub(crate) fn with_etag(mut res: Response, version: Version) -> Response {
    res.headers_mut()
        .insert(ETAG, HeaderValue::from(version.get()));
    res
}

/// 422 / 1001 with `fields`.
pub(crate) fn invalid(detail: &'static str, fields: Vec<FieldErr>) -> Problem {
    let mut err = Error::new(ErrorCode::Validation, detail);
    err.fields.extend(fields);
    err.into()
}
