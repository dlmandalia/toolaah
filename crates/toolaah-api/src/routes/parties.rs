//! M25 party write routes (U1.60): the five writes of `contracts/openapi/paths/parties.yaml`, each
//! calling the M05 `PartyService` port. `X-Source`/`X-Actor`/`X-Msg-Id` become the `WriteCtx`
//! (FR-95); there is no role, scope or field rule (FR-4). Every request error is answered before
//! the service is called.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{FromRef, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{patch, post};
use axum::{Json, Router};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use toolaah_ports::{
    Error, ErrorCode as PortCode, FieldErr, Party, PartyCreate, PartyPatch, PartyRole,
    PartyService, Source, WriteCtx,
};
use toolaah_types::{LegalEntityId, PartyId, Version};

use crate::r#gen::error_code::ErrorCode;
use crate::r#gen::openapi::{Party as PartyBody, PartyRolesItem, ProblemFieldsItem};

/// Keys of `PartyCreate`, which has `additionalProperties: false` (core-v1.yaml).
const CREATE_KEYS: &[&str] = &[
    "code",
    "display_name",
    "legal_entity_id",
    "tds_rate_bp",
    "roles",
];

/// Routes relative to the `/v1` base (paths/parties.yaml).
pub fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    Arc<dyn PartyService>: FromRef<S>,
{
    Router::new()
        .route("/parties", post(create_party))
        .route("/parties/{id}", patch(edit_party))
        .route("/parties/{id}/aliases", post(add_alias))
        .route("/parties/{id}/numbers", post(add_number))
        .route("/parties/{id}/gst-cos", post(add_gst_co))
}

/// RFC 9457 body (04-lld/00-error-codes §1; core-v1.yaml `Problem`).
#[derive(Serialize)]
struct Problem {
    r#type: String,
    title: &'static str,
    status: u16,
    code: &'static str,
    code_num: u16,
    detail: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fields: Vec<ProblemFieldsItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ask_id: Option<String>,
    trace_id: String,
}

/// Target of an `{id}` route: write context, party id and `If-Match` version.
struct Target {
    ctx: WriteCtx,
    id: PartyId,
    expected: Version,
}

/// Why an `{id}` request was refused before any service call.
enum Rejected {
    /// No `If-Match`: 428 `PRECONDITION_REQUIRED` (errors.toml 1006).
    NoIfMatch,
    /// 422 `VALIDATION` listing each failed header or field.
    Invalid(Vec<FieldErr>),
}

impl Rejected {
    fn response(self) -> Response {
        match self {
            Rejected::NoIfMatch => problem(&Error::new(
                PortCode::PreconditionRequired,
                "If-Match is required",
            )),
            Rejected::Invalid(errs) => invalid(errs),
        }
    }
}

async fn create_party(
    State(svc): State<Arc<dyn PartyService>>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let mut errs = Vec::new();
    let ctx = write_ctx(&headers, &mut errs);
    let create = object(body, &mut errs).and_then(|obj| party_create(&obj, &mut errs));
    match (ctx, create) {
        (Some(ctx), Some(create)) if errs.is_empty() => {
            reply(svc.create(&ctx, create).await, StatusCode::CREATED)
        }
        _ => invalid(errs),
    }
}

async fn edit_party(
    State(svc): State<Arc<dyn PartyService>>,
    headers: HeaderMap,
    path: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    match target(&headers, path, body, party_patch) {
        Ok((t, patch)) => reply(
            svc.edit(&t.ctx, t.id, t.expected, patch).await,
            StatusCode::OK,
        ),
        Err(rejected) => rejected.response(),
    }
}

async fn add_alias(
    State(svc): State<Arc<dyn PartyService>>,
    headers: HeaderMap,
    path: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    match target(&headers, path, body, |obj, errs| {
        required::<String>(obj, "alias", errs)
    }) {
        Ok((t, alias)) => reply(
            svc.add_alias(&t.ctx, t.id, t.expected, alias).await,
            StatusCode::OK,
        ),
        Err(rejected) => rejected.response(),
    }
}

async fn add_number(
    State(svc): State<Arc<dyn PartyService>>,
    headers: HeaderMap,
    path: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    match target(&headers, path, body, |obj, errs| {
        required::<String>(obj, "wa_number", errs)
    }) {
        Ok((t, number)) => reply(
            svc.add_number(&t.ctx, t.id, t.expected, number).await,
            StatusCode::OK,
        ),
        Err(rejected) => rejected.response(),
    }
}

async fn add_gst_co(
    State(svc): State<Arc<dyn PartyService>>,
    headers: HeaderMap,
    path: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    match target(&headers, path, body, |obj, errs| {
        required::<i64>(obj, "legal_entity_id", errs).map(LegalEntityId::new)
    }) {
        Ok((t, le)) => reply(
            svc.add_gst_co(&t.ctx, t.id, t.expected, le).await,
            StatusCode::OK,
        ),
        Err(rejected) => rejected.response(),
    }
}

/// Checks an `{id}` request. A missing `If-Match` is 428 (errors.toml 1006); every other
/// header, id or body error is one 422 listing each failed field.
fn target<T>(
    headers: &HeaderMap,
    path: Result<Path<String>, PathRejection>,
    body: Result<Bytes, BytesRejection>,
    parse: impl FnOnce(&Map<String, Value>, &mut Vec<FieldErr>) -> Option<T>,
) -> Result<(Target, T), Rejected> {
    let Some(raw) = headers.get(header::IF_MATCH) else {
        return Err(Rejected::NoIfMatch);
    };
    let mut errs = Vec::new();
    let expected = version(raw);
    if expected.is_none() {
        errs.push(FieldErr::new("If-Match", "type"));
    }
    let id = path
        .ok()
        .and_then(|Path(raw)| raw.parse::<i64>().ok())
        .map(PartyId::new);
    if id.is_none() {
        errs.push(FieldErr::new("id", "type"));
    }
    let ctx = write_ctx(headers, &mut errs);
    let value = object(body, &mut errs).and_then(|obj| parse(&obj, &mut errs));
    match (ctx, id, expected, value) {
        (Some(ctx), Some(id), Some(expected), Some(value)) if errs.is_empty() => {
            Ok((Target { ctx, id, expected }, value))
        }
        _ => Err(Rejected::Invalid(errs)),
    }
}

/// `If-Match` as a version: a bare integer, or the integer in double quotes.
fn version(raw: &HeaderValue) -> Option<Version> {
    let text = raw.to_str().ok()?;
    let bare = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(text);
    bare.parse::<i32>().ok().map(Version::new)
}

/// `WriteCtx` from `X-Source`, `X-Actor` and `X-Msg-Id`; also checks `Idempotency-Key` is present.
fn write_ctx(headers: &HeaderMap, errs: &mut Vec<FieldErr>) -> Option<WriteCtx> {
    if !headers.contains_key("Idempotency-Key") {
        errs.push(FieldErr::new("Idempotency-Key", "required"));
    }
    let source = match text(headers, "X-Source", errs) {
        Some("ui") => Some(Source::Ui),
        Some("wa") => Some(Source::Wa),
        Some(_) => {
            errs.push(FieldErr::new("X-Source", "enum"));
            None
        }
        None => {
            if !headers.contains_key("X-Source") {
                errs.push(FieldErr::new("X-Source", "required"));
            }
            None
        }
    };
    let actor = text(headers, "X-Actor", errs).map(str::to_owned);
    let msg_id = text(headers, "X-Msg-Id", errs).map(str::to_owned);
    let source = source?;
    let actor = actor.unwrap_or_else(|| if source == Source::Ui { "ui" } else { "" }.to_owned());
    let mut ctx = WriteCtx::new(source, actor);
    ctx.msg_id = msg_id;
    Some(ctx)
}

/// A header as text; a value that is not visible ASCII is a `type` error.
fn text<'a>(
    headers: &'a HeaderMap,
    name: &'static str,
    errs: &mut Vec<FieldErr>,
) -> Option<&'a str> {
    let value = headers.get(name)?;
    match value.to_str() {
        Ok(text) => Some(text),
        Err(_) => {
            errs.push(FieldErr::new(name, "type"));
            None
        }
    }
}

/// The body as a JSON object.
fn object(
    body: Result<Bytes, BytesRejection>,
    errs: &mut Vec<FieldErr>,
) -> Option<Map<String, Value>> {
    match body.ok().map(|b| serde_json::from_slice::<Value>(&b)) {
        Some(Ok(Value::Object(obj))) => Some(obj),
        Some(Ok(_)) => {
            errs.push(FieldErr::new("body", "object"));
            None
        }
        _ => {
            errs.push(FieldErr::new("body", "json"));
            None
        }
    }
}

/// An optional field; a value of the wrong type is a `type` error.
fn field<T: DeserializeOwned>(
    obj: &Map<String, Value>,
    key: &'static str,
    errs: &mut Vec<FieldErr>,
) -> Option<T> {
    match T::deserialize(obj.get(key)?) {
        Ok(value) => Some(value),
        Err(_) => {
            errs.push(FieldErr::new(key, "type"));
            None
        }
    }
}

/// A required field; absent is a `required` error.
fn required<T: DeserializeOwned>(
    obj: &Map<String, Value>,
    key: &'static str,
    errs: &mut Vec<FieldErr>,
) -> Option<T> {
    if !obj.contains_key(key) {
        errs.push(FieldErr::new(key, "required"));
        return None;
    }
    field(obj, key, errs)
}

/// `roles`: an array of `client`/`supplier`; any other item is an `enum` error at `roles[i]`.
fn roles(obj: &Map<String, Value>, errs: &mut Vec<FieldErr>) -> Option<Vec<PartyRole>> {
    let items = field::<Vec<Value>>(obj, "roles", errs)?;
    let mut roles = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        match item.as_str() {
            Some("client") => roles.push(PartyRole::Client),
            Some("supplier") => roles.push(PartyRole::Supplier),
            _ => errs.push(FieldErr::new(format!("roles[{i}]"), "enum")),
        }
    }
    Some(roles)
}

fn party_create(obj: &Map<String, Value>, errs: &mut Vec<FieldErr>) -> Option<PartyCreate> {
    for key in obj.keys() {
        if !CREATE_KEYS.contains(&key.as_str()) {
            errs.push(FieldErr::new(key.clone(), "unknown"));
        }
    }
    let code = required::<String>(obj, "code", errs);
    let display_name = required::<String>(obj, "display_name", errs);
    let legal_entity_id = required::<i64>(obj, "legal_entity_id", errs);
    let tds_rate_bp = field::<i32>(obj, "tds_rate_bp", errs);
    let roles = roles(obj, errs);
    let mut create = PartyCreate::new(code?, display_name?, LegalEntityId::new(legal_entity_id?));
    create.tds_rate_bp = tds_rate_bp;
    create.roles = roles.unwrap_or_default();
    Some(create)
}

/// A patch with each sent field `Some` and each absent field `None`.
fn party_patch(obj: &Map<String, Value>, errs: &mut Vec<FieldErr>) -> Option<PartyPatch> {
    let mut patch = PartyPatch::default();
    patch.code = field(obj, "code", errs);
    patch.display_name = field(obj, "display_name", errs);
    patch.legal_entity_id = field::<i64>(obj, "legal_entity_id", errs).map(LegalEntityId::new);
    patch.tds_rate_bp = field(obj, "tds_rate_bp", errs);
    patch.roles = roles(obj, errs);
    Some(patch)
}

/// The party as JSON with `ETag: <version>`, or the service error as problem+json.
fn reply(result: Result<Party, Error>, status: StatusCode) -> Response {
    let party = match result {
        Ok(party) => party,
        Err(err) => return problem(&err),
    };
    let Some(body) = party_body(&party) else {
        return problem(&Error::new(
            PortCode::Internal,
            "party role has no wire form",
        ));
    };
    let etag = HeaderValue::from(party.version.get());
    (status, [(header::ETAG, etag)], Json(body)).into_response()
}

fn party_body(party: &Party) -> Option<PartyBody> {
    let roles = party
        .roles
        .iter()
        .map(|role| match role {
            PartyRole::Client => Some(PartyRolesItem::Client),
            PartyRole::Supplier => Some(PartyRolesItem::Supplier),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(PartyBody {
        code: party.code.clone(),
        display_name: party.display_name.clone(),
        id: party.id.get(),
        legal_entity_id: party.legal_entity_id.get(),
        roles: Some(roles),
        tds_rate_bp: party.tds_rate_bp.map(i64::from),
        version: i64::from(party.version.get()),
    })
}

/// 422 `VALIDATION` listing each failed header or field.
fn invalid(errs: Vec<FieldErr>) -> Response {
    let mut err = Error::new(PortCode::Validation, "request failed validation");
    err.fields.extend(errs);
    problem(&err)
}

/// problem+json for `err`. The status is the generated `ErrorCode::http()` of the same number;
/// a code with no HTTP status, or no generated code, is 500 `INTERNAL`.
fn problem(err: &Error) -> Response {
    let (code, status) = ErrorCode::ALL
        .iter()
        .copied()
        .find(|code| *code as u16 == err.code.num())
        .and_then(|code| Some((code, StatusCode::from_u16(code.http()?).ok()?)))
        .unwrap_or((ErrorCode::INTERNAL, StatusCode::INTERNAL_SERVER_ERROR));
    let body = Problem {
        r#type: format!("urn:toolaah:err:{}", code.code()),
        title: code.code(),
        status: status.as_u16(),
        code: code.code(),
        code_num: code as u16,
        detail: err.detail.to_string(),
        fields: err
            .fields
            .iter()
            .map(|f| ProblemFieldsItem {
                path: f.path.to_string(),
                rule: f.rule.to_string(),
            })
            .collect(),
        ask_id: err.ask_id.map(|id| id.get().to_string()),
        trace_id: String::new(),
    };
    (
        status,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        )],
        Json(body),
    )
        .into_response()
}
