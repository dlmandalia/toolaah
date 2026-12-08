//! ORDER: 80
//! Wires the outbound settings, the outbound gate and the held outbox (U2.45;
//! 04-lld/06-delta-v032-data.md §4; paths/outbound.yaml; FR-133, FR-134, FR-135; ADR-021):
//! `GET`/`PATCH /v1/settings/{products,payable-wording,lks-allowlist,outbox.trading_day_end}`,
//! `GET /v1/settings/outbound-gate`, `POST /v1/settings/outbound-gate/{close,open}`,
//! `GET /v1/outbox/held` and `POST /v1/outbox/held/{id}/{release,drop}`.
//!
//! The settings and gate handlers call the U2.41 `toolaah_settings::outbound_gate` functions over the
//! `Settings` port; validation, the version bump, `allowlist_version` and the FR-2 event stay there.
//! A missing key reads at version 0, the `expected` a first write needs. Open needs `confirm: true`
//! and a non-blank `approval_text`, else 2012 `APPROVAL_REQUIRED` before the gate is touched; it
//! changes no held row. The held rows go through the [`HeldOutbox`] seam, one id per call: release
//! answers 2011 `GATE_STILL_CLOSED` from the seam while gated, an unknown id is 404 / 1003. No route
//! acts on more than one held row. Auth and write headers are as in `wire/contacts.rs`; the actor is
//! the `X-Actor` header, never a body field. U2.44 exports no list, release or drop API and the
//! router is not mounted in the app yet, so the U0.9 seed `wire` applies
//! (evidence/U2.45/defects.md).
//!
//! CR-093 (ADR-029 S-03): `POST /v1/settings/outbound-gate/{open,close}`,
//! `PATCH /v1/settings/lks-allowlist` and `POST /v1/outbox/held/{id}/release` also need header
//! `X-Gate-Key` matching the router's [`GateKey`] (constant-time). Order: the bearer check (401),
//! then the key, then every check above. A missing, wrong or non-visible-ASCII key, or an unset
//! [`GateKey`], answers `edge::forbidden` (403) with no settings write and no [`HeldOutbox`] call.
//! The GETs, `drop` and the other settings PATCHes are not gated. Every allowlist entry must end in
//! `@g.us` with a non-empty part before it and no other `@`, else 422 / 1001 rule `group_jid`
//! before `set`; an empty list is valid. [`GateKey::load`] reads the key from its own secret file
//! once, trimmed; any failure leaves it unset (fail closed). Nothing calls `router` yet, so nothing
//! calls `GateKey::load` in production (evidence/CR-093/defects.md).

use std::fmt;
use std::future::Future;
use std::io::ErrorKind;
use std::path::Path as FsPath;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use toolaah_api::edge::{Problem, forbidden};
use toolaah_api::routes::wa::BridgeAuth;
use toolaah_outbox::handoff::DestClass;
use toolaah_ports::{Error, ErrorCode, FieldErr, Settings, WriteCtx};
use toolaah_settings::outbound_gate::{
    self as gate, GateState, PAYABLE_WORDING_KEY, PRODUCT_LIST_KEY, Product, TRADING_DAY_END_KEY,
};
use toolaah_types::{OutboxId, PartyId, Version};

use super::contacts::{authorize, if_match, invalid, object, with_etag, write_ctx};

/// A held outbox state (sql/0203).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldState {
    /// `HELD_GATED`: held by the gate or a party switch.
    Gated,
    /// `HELD_EXPIRED`: held past the trading day end (FR-135).
    Expired,
}

impl HeldState {
    /// The `outbox.state` string.
    pub fn as_str(self) -> &'static str {
        match self {
            HeldState::Gated => "HELD_GATED",
            HeldState::Expired => "HELD_EXPIRED",
        }
    }
}

/// One held row as `GET /v1/outbox/held` lists it (paths/outbound.yaml).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldRow {
    /// `outbox.id`.
    pub id: OutboxId,
    /// `outbox.kind`.
    pub kind: String,
    /// `HELD_GATED` or `HELD_EXPIRED`.
    pub state: HeldState,
    /// The party whose switch gates the row, if any.
    pub party_id: Option<PartyId>,
    /// `outbox.dest_class`, once classified.
    pub dest_class: Option<DestClass>,
    /// `outbox.held_at`, RFC 3339 UTC.
    pub held_at: String,
}

/// The U2.44 held-outbox actions behind the routes. Each acts on one row and writes its own FR-2
/// event; release refuses with 2011 while the gate is CLOSED or the row's party switch is OFF.
pub trait HeldOutbox: Send + Sync + 'static {
    /// `HELD_GATED` and `HELD_EXPIRED` rows, oldest `held_at` first.
    fn list(&self) -> impl Future<Output = Result<Vec<HeldRow>, Error>> + Send;
    /// Releases row `id`; its state afterwards (`NEW`). 1003 unknown id, 2011 still gated.
    fn release(
        &self,
        ctx: &WriteCtx,
        id: OutboxId,
    ) -> impl Future<Output = Result<String, Error>> + Send;
    /// Drops row `id` without sending it; its state afterwards. 1003 unknown id.
    fn drop_row(
        &self,
        ctx: &WriteCtx,
        id: OutboxId,
    ) -> impl Future<Output = Result<String, Error>> + Send;
}

/// The `X-Gate-Key` secret for the gated routes; `Debug` prints `GateKey(***)` or
/// `GateKey(unset)` and nothing returns the value.
#[derive(Clone)]
pub struct GateKey(Option<Arc<[u8]>>);

impl GateKey {
    /// No key: every gated route answers 403.
    pub fn unset() -> GateKey {
        GateKey(None)
    }

    /// `value` as the key; empty or all-whitespace is unset.
    pub fn new(value: String) -> GateKey {
        if value.trim().is_empty() {
            GateKey::unset()
        } else {
            GateKey(Some(Arc::from(value.into_bytes())))
        }
    }

    /// The trimmed contents of `path`, read once. A missing, unreadable, non-UTF-8 or empty file
    /// is unset, with one stderr line naming the path and the reason, never the contents.
    pub fn load(path: &FsPath) -> GateKey {
        let refuse = |reason: &str| {
            eprintln!(
                "toolaah-core-bin: gate key file {}: {reason}; gated routes answer 403",
                path.display()
            );
            GateKey::unset()
        };
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return refuse("missing"),
            Err(_) => return refuse("unreadable"),
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return refuse("not UTF-8");
        };
        match text.trim() {
            "" => refuse("empty"),
            value => GateKey::new(value.to_owned()),
        }
    }

    /// True when `presented` equals the key; false when unset. Equal lengths are compared with
    /// an XOR fold over every byte, no early exit.
    pub fn matches(&self, presented: &[u8]) -> bool {
        let Some(key) = &self.0 else {
            return false;
        };
        if key.len() != presented.len() {
            return false;
        }
        key.iter()
            .zip(presented)
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
    }
}

impl fmt::Debug for GateKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(_) => f.write_str("GateKey(***)"),
            None => f.write_str("GateKey(unset)"),
        }
    }
}

/// The gated-route header.
const GATE_KEY_HEADER: &str = "X-Gate-Key";

struct Ctx<H> {
    settings: Arc<dyn Settings>,
    held: Arc<H>,
    auth: Arc<dyn BridgeAuth>,
    gate_key: GateKey,
}

impl<H> Clone for Ctx<H> {
    fn clone(&self) -> Self {
        Ctx {
            settings: self.settings.clone(),
            held: self.held.clone(),
            auth: self.auth.clone(),
            gate_key: self.gate_key.clone(),
        }
    }
}

/// A gated route's refusal: a problem, or the 403 for a missing or wrong `X-Gate-Key`.
enum Refuse {
    Problem(Problem),
    Forbidden,
}

impl From<Problem> for Refuse {
    fn from(p: Problem) -> Refuse {
        Refuse::Problem(p)
    }
}

impl From<Error> for Refuse {
    fn from(e: Error) -> Refuse {
        Refuse::Problem(e.into())
    }
}

impl IntoResponse for Refuse {
    fn into_response(self) -> Response {
        match self {
            Refuse::Problem(p) => p.into_response(),
            Refuse::Forbidden => forbidden("X-Gate-Key missing or wrong"),
        }
    }
}

/// A router with only the routes in the module doc; `gate_key` guards the gated routes.
pub fn router<H: HeldOutbox>(
    settings: Arc<dyn Settings>,
    held: Arc<H>,
    auth: Arc<dyn BridgeAuth>,
    gate_key: GateKey,
) -> Router {
    Router::new()
        .route(
            "/v1/settings/products",
            get(get_products::<H>).patch(set_products::<H>),
        )
        .route(
            "/v1/settings/payable-wording",
            get(get_wording::<H>).patch(set_wording::<H>),
        )
        .route(
            "/v1/settings/lks-allowlist",
            get(get_allowlist::<H>).patch(set_allowlist::<H>),
        )
        .route(
            "/v1/settings/outbox.trading_day_end",
            get(get_day_end::<H>).patch(set_day_end::<H>),
        )
        .route("/v1/settings/outbound-gate", get(get_gate::<H>))
        .route("/v1/settings/outbound-gate/close", post(close::<H>))
        .route("/v1/settings/outbound-gate/open", post(open::<H>))
        .route("/v1/outbox/held", get(list::<H>))
        .route("/v1/outbox/held/{id}/release", post(release::<H>))
        .route("/v1/outbox/held/{id}/drop", post(drop_row::<H>))
        .with_state(Ctx {
            settings,
            held,
            auth,
            gate_key,
        })
}

/// The bearer check (401 unchanged), then `X-Gate-Key`: visible ASCII matching the key, else 403.
fn gate_ok<H>(s: &Ctx<H>, headers: &HeaderMap) -> Result<(), Refuse> {
    authorize(headers, &*s.auth)?;
    let presented = headers
        .get(GATE_KEY_HEADER)
        .map(|v| v.as_bytes())
        .filter(|b| b.iter().all(u8::is_ascii_graphic));
    match presented {
        Some(b) if s.gate_key.matches(b) => Ok(()),
        _ => Err(Refuse::Forbidden),
    }
}

/// Auth and `X-Source` for a read.
fn read_ok<H>(s: &Ctx<H>, headers: &HeaderMap) -> Result<(), Problem> {
    authorize(headers, &*s.auth)?;
    write_ctx(headers, false)?;
    Ok(())
}

/// Auth, `If-Match`, write headers and the body `value` of a settings `PATCH`.
fn patch_input<H>(
    s: &Ctx<H>,
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<(WriteCtx, Version, Value), Problem> {
    authorize(headers, &*s.auth)?;
    patch_body(headers, body)
}

/// `If-Match`, write headers and the body `value` of a settings `PATCH`.
fn patch_body(headers: &HeaderMap, body: &Bytes) -> Result<(WriteCtx, Version, Value), Problem> {
    let expected = if_match(headers)?;
    let ctx = write_ctx(headers, true)?;
    let Some(value) = object(body)?.remove("value") else {
        return Err(invalid(
            "value is required",
            vec![FieldErr::new("value", "required")],
        ));
    };
    Ok((ctx, expected, value))
}

/// `value` as `T`, else 422 / 1001 on `value`.
fn value_as<T: serde::de::DeserializeOwned>(
    value: Value,
    rule: &'static str,
) -> Result<T, Problem> {
    serde_json::from_value(value)
        .map_err(|_| invalid("invalid value", vec![FieldErr::new("value", rule)]))
}

/// The row `ver` of `key`, 0 when the key is missing.
fn version_of(settings: &dyn Settings, key: &str) -> Result<Version, Problem> {
    match settings.get(key) {
        Ok(setting) => Ok(setting.version),
        Err(e) if e.code == ErrorCode::NotFound => Ok(Version::new(0)),
        Err(e) => Err(e.into()),
    }
}

/// 200 `{version, value}` with `ETag: <version>`.
fn versioned(version: Version, value: Value) -> Response {
    with_etag(
        Json(json!({"version": version.get(), "value": value})).into_response(),
        version,
    )
}

async fn get_products<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    headers: HeaderMap,
) -> Result<Response, Problem> {
    read_ok(&s, &headers)?;
    let version = version_of(&*s.settings, PRODUCT_LIST_KEY)?;
    let list = gate::read_products(&*s.settings)?;
    Ok(versioned(version, json!(list)))
}

async fn set_products<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Problem> {
    let (ctx, expected, value) = patch_input(&s, &headers, &body)?;
    let list: Vec<Product> = value_as(value, "product_array")?;
    let version = gate::set_products(&*s.settings, &ctx, expected, &list).await?;
    Ok(versioned(version, json!(list)))
}

async fn get_wording<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    headers: HeaderMap,
) -> Result<Response, Problem> {
    read_ok(&s, &headers)?;
    let version = version_of(&*s.settings, PAYABLE_WORDING_KEY)?;
    let text = gate::read_payable_wording(&*s.settings)?;
    Ok(versioned(version, json!(text)))
}

async fn set_wording<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Problem> {
    let (ctx, expected, value) = patch_input(&s, &headers, &body)?;
    let text: String = value_as(value, "string")?;
    let version = gate::set_payable_wording(&*s.settings, &ctx, expected, &text).await?;
    Ok(versioned(version, json!(text)))
}

/// `{version, value, allowlist_version}`; both versions are the row `ver` (ADR-024).
fn allowlist_body(version: Version, jids: &[String]) -> Response {
    let v = version.get();
    with_etag(
        Json(json!({"version": v, "value": jids, "allowlist_version": v})).into_response(),
        version,
    )
}

async fn get_allowlist<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    headers: HeaderMap,
) -> Result<Response, Problem> {
    read_ok(&s, &headers)?;
    let list = gate::read_allowlist(&*s.settings)?;
    let version = list.allowlist_version.unwrap_or(Version::new(0));
    Ok(allowlist_body(version, &list.jids))
}

/// True for `<id>@g.us` with a non-empty `<id>` holding no `@`.
fn group_jid(jid: &str) -> bool {
    jid.strip_suffix("@g.us")
        .is_some_and(|id| !id.is_empty() && !id.contains('@'))
}

async fn set_allowlist<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refuse> {
    gate_ok(&s, &headers)?;
    let (ctx, expected, value) = patch_body(&headers, &body)?;
    let jids: Vec<String> = value_as(value, "string_array")?;
    if !jids.iter().all(|j| group_jid(j)) {
        return Err(invalid(
            "allowlist entries must be group JIDs",
            vec![FieldErr::new("value", "group_jid")],
        )
        .into());
    }
    let version = gate::set_allowlist(&*s.settings, &ctx, expected, &jids).await?;
    Ok(allowlist_body(version, &jids))
}

async fn get_day_end<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    headers: HeaderMap,
) -> Result<Response, Problem> {
    read_ok(&s, &headers)?;
    let version = version_of(&*s.settings, TRADING_DAY_END_KEY)?;
    let end = gate::read_trading_day_end(&*s.settings)?;
    let text = format!("{:02}:{:02}", end.hour, end.minute);
    Ok(versioned(version, json!(text)))
}

async fn set_day_end<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Problem> {
    let (ctx, expected, value) = patch_input(&s, &headers, &body)?;
    let text: String = value_as(value, "hhmm_00_00_23_59")?;
    let version = gate::set_trading_day_end(&*s.settings, &ctx, expected, &text).await?;
    Ok(versioned(version, json!(text)))
}

/// `{state, gate_version}` (paths/outbound.yaml).
fn gate_body(state: GateState, version: Version) -> Response {
    let state = match state {
        GateState::Open => "OPEN",
        GateState::Closed => "CLOSED",
    };
    Json(json!({"state": state, "gate_version": version.get()})).into_response()
}

/// The current `gate_version`, 0 when the key is missing.
fn gate_version(settings: &dyn Settings) -> Result<Version, Problem> {
    Ok(gate::read_gate(settings)?
        .gate_version
        .unwrap_or(Version::new(0)))
}

async fn get_gate<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    headers: HeaderMap,
) -> Result<Response, Problem> {
    read_ok(&s, &headers)?;
    let g = gate::read_gate(&*s.settings)?;
    Ok(gate_body(
        g.state,
        g.gate_version.unwrap_or(Version::new(0)),
    ))
}

async fn close<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    headers: HeaderMap,
) -> Result<Response, Refuse> {
    gate_ok(&s, &headers)?;
    let ctx = write_ctx(&headers, true)?;
    let expected = gate_version(&*s.settings)?;
    let version = gate::close_gate(&*s.settings, &ctx, expected).await?;
    Ok(gate_body(GateState::Closed, version))
}

/// 2012 unless the body has `confirm: true` and a non-blank `approval_text`; no write then.
async fn open<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refuse> {
    gate_ok(&s, &headers)?;
    let ctx = write_ctx(&headers, true)?;
    let obj = serde_json::from_slice::<Value>(&body).ok();
    let confirm = obj.as_ref().and_then(|o| o.get("confirm")) == Some(&Value::Bool(true));
    let text = obj
        .as_ref()
        .and_then(|o| o.get("approval_text"))
        .and_then(Value::as_str)
        .filter(|t| !t.trim().is_empty());
    let (true, Some(text)) = (confirm, text) else {
        return Err(Error::new(
            ErrorCode::ApprovalRequired,
            "opening the gate needs confirm: true and approval_text",
        )
        .into());
    };
    let expected = gate_version(&*s.settings)?;
    let version = gate::open_gate(&*s.settings, &ctx, expected, text).await?;
    Ok(gate_body(GateState::Open, version))
}

async fn list<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    headers: HeaderMap,
) -> Result<Response, Problem> {
    read_ok(&s, &headers)?;
    let rows: Vec<Value> = s
        .held
        .list()
        .await?
        .iter()
        .map(|r| {
            json!({
                "id": r.id.get(),
                "kind": r.kind,
                "state": r.state.as_str(),
                "party_id": r.party_id.map(|p| p.get()),
                "dest_class": r.dest_class.map(DestClass::as_str),
                "held_at": r.held_at,
            })
        })
        .collect();
    Ok(Json(Value::Array(rows)).into_response())
}

/// Auth, write headers and the path id of a one-row action; a non-integer id is 404 / 1003.
fn action_input<H>(
    s: &Ctx<H>,
    headers: &HeaderMap,
    id: &str,
) -> Result<(WriteCtx, OutboxId), Problem> {
    authorize(headers, &*s.auth)?;
    action_body(headers, id)
}

/// Write headers and the path id of a one-row action.
fn action_body(headers: &HeaderMap, id: &str) -> Result<(WriteCtx, OutboxId), Problem> {
    let ctx = write_ctx(headers, true)?;
    let id = id
        .parse()
        .map(OutboxId::new)
        .map_err(|_| Error::new(ErrorCode::NotFound, "held row not found"))?;
    Ok((ctx, id))
}

async fn release<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, Refuse> {
    gate_ok(&s, &headers)?;
    let (ctx, id) = action_body(&headers, &id)?;
    let state = s.held.release(&ctx, id).await?;
    Ok(Json(json!({"id": id.get(), "state": state})).into_response())
}

async fn drop_row<H: HeldOutbox>(
    State(s): State<Ctx<H>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, Problem> {
    let (ctx, id) = action_input(&s, &headers, &id)?;
    let state = s.held.drop_row(&ctx, id).await?;
    Ok(Json(json!({"id": id.get(), "state": state})).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A per-test file under the temp dir holding `bytes`.
    fn key_file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("toolaah-gate-key-{}-{name}", std::process::id()));
        assert!(std::fs::write(&path, bytes).is_ok());
        path
    }

    #[test]
    fn gate_key_load_trims_the_file() {
        let path = key_file("trimmed", b"  gate-key-7f3a91\r\n");
        let key = GateKey::load(&path);
        let _ = std::fs::remove_file(&path);
        assert!(key.matches(b"gate-key-7f3a91"));
        assert!(!key.matches(b"  gate-key-7f3a91\r\n"));
        assert_eq!(format!("{key:?}"), "GateKey(***)");
    }

    #[test]
    fn gate_key_load_missing_empty_or_non_utf8_is_unset() {
        let missing = std::env::temp_dir().join("toolaah-gate-key-does-not-exist");
        assert_eq!(format!("{:?}", GateKey::load(&missing)), "GateKey(unset)");
        for (name, bytes) in [
            ("empty", &b""[..]),
            ("blank", &b" \n\t "[..]),
            ("binary", &[0xff, 0xfe, 0x41][..]),
        ] {
            let path = key_file(name, bytes);
            let key = GateKey::load(&path);
            let _ = std::fs::remove_file(&path);
            assert_eq!(format!("{key:?}"), "GateKey(unset)", "{name}");
            assert!(!key.matches(b""), "{name}");
        }
    }

    #[test]
    fn gate_key_debug_never_shows_the_value() {
        let key = GateKey::new("gate-key-7f3a91".to_owned());
        let shown = format!("{key:?} {key:#?}");
        assert!(!shown.contains("7f3a91"), "Debug leaks the value");
        assert_eq!(format!("{:?}", GateKey::unset()), "GateKey(unset)");
        assert_eq!(
            format!("{:?}", GateKey::new("  ".to_owned())),
            "GateKey(unset)"
        );
    }

    #[test]
    fn gate_key_matches_equal_different_and_length() {
        let key = GateKey::new("gate-key-7f3a91".to_owned());
        assert!(key.matches(b"gate-key-7f3a91"));
        assert!(!key.matches(b"gate-key-7f3a92"));
        assert!(!key.matches(b"gate-key-7f3a9"));
        assert!(!key.matches(b"gate-key-7f3a911"));
        assert!(!key.matches(b"GATE-KEY-7F3A91"));
        assert!(!key.matches(b""));
        assert!(!GateKey::unset().matches(b""));
        assert!(!GateKey::unset().matches(b"gate-key-7f3a91"));
    }

    #[test]
    fn gate_key_group_jid_rule() {
        assert!(group_jid("120363@g.us"));
        assert!(group_jid("1203-63@g.us"));
        assert!(!group_jid("@g.us"));
        assert!(!group_jid("919800000001@s.whatsapp.net"));
        assert!(!group_jid("919800000001@s.whatsapp.net@g.us"));
        assert!(!group_jid("120363@g.us "));
        assert!(!group_jid("120363@g.us.evil"));
        assert!(!group_jid("120363@G.US"));
    }
}
