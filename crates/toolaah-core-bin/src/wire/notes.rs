//! ORDER: 70
//! Wires the M25 notes, settlement and qty-cut routes (U2.28; 04-lld/05-delta-v027-notes.md §2;
//! 04-lld/05-delta-v027-layout.md §3, §5; paths/notes.yaml; FR-126, FR-127):
//! `POST /v1/trades/{id}/qty-cut`, `GET /v1/settlements`, `GET /v1/settlements/{id}`,
//! `GET /v1/notes`, `GET /v1/notes/{id}`, `PATCH /v1/notes/{id}` and `POST /v1/notes/{id}/cancel`.
//!
//! Each handler checks the request, makes one call into the M38 `NoteService` or `SettleService`
//! slot of `AppState` and maps the answer; a port error is problem+json through `toolaah-api`'s
//! `Problem`. Money, numbering, settle and status rules stay in M38. Edit and cancel need
//! `If-Match` (428 / 1006 before the port); qty-cut takes it optionally. An unset slot is 503 / 3004.
//! The three writes check the bridge bearer first (core-v1.yaml `Access`): `X-Source: wa` without a
//! valid bearer, or any wrong bearer, is 401 / 1005 before the port.
//!
//! `app::router` mounts [`router`] in the served core router at [`PATHS`] (CR-119), inside its own
//! `edge::wrap`, with the api's `bridge_auth` or, without one, a deny-all `BridgeAuth`, so every
//! bearer is 401 there (evidence/CR-119/defects.md D-602c).
//!
//! With `Deps.pg` present `wire` sets both M38 slots (D-602b; evidence/U2.28/defects.md (b)-(d)):
//! `NoteService` is `Notes<PgNoteStore>` and `SettleService` is `Settle` over `PgNoteStore`,
//! `PgSettleStore`, `TradeCutter<PgCutStore>` and the M02 hash rule `ledger_event_hash`, every store
//! on the `PgDb` reads pool; writes go through the caller's `Tx` from `Deps.db`. `PgCutStore` and
//! the two M38 stores take their locks in that `Tx` and read rows through the pool after the locks,
//! before the txn writes them. `SettleConfig` takes the Settings `fr60_bullion_jid` and
//! `fr60_delivery_jid`, read once at wire time (a change needs a restart); when either is missing,
//! empty or not a JSON string `SettleService` stays unset (503 / 3004, exit 4 in prod), never a
//! placeholder jid. Without a `PgDb` both slots stay unset.
//!
//! CR-165: the same `Settle` instance also fills the `StateBuilder` late `SettleService` cell
//! (`fill_late_settle_service`), which the WA flow wired earlier (ORDER 52) reaches M38 through.
//! When `SettleService` stays unset the cell stays empty, so the WA cut and answer paths get 3004.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::header::IF_MATCH;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde_json::{Map, Value, json};
use toolaah_api::edge::Problem;
use toolaah_api::routes::wa::BridgeAuth;
#[cfg(feature = "postgres")]
use toolaah_notes::note::Notes;
#[cfg(feature = "postgres")]
use toolaah_notes::settle::{Settle, SettleConfig, SettlePorts};
#[cfg(feature = "postgres")]
use toolaah_notes::store::{PgNoteStore, PgSettleStore, TradeCutter, ledger_event_hash};
#[cfg(feature = "postgres")]
use toolaah_ports::Settings;
use toolaah_ports::{
    Error, ErrorCode, FieldErr, IstDate, Note, NoteDirection, NoteFilter, NoteId, NoteKind,
    NoteService, NoteStatus, QtyCut, SettleService, Settlement, SettlementId, Source,
};
#[cfg(feature = "postgres")]
use toolaah_trade::pg::PgCutStore;
use toolaah_types::{IssuerId, Money, Qty, TradeId};

use super::contacts::{authorize, if_match, invalid, object, with_etag, write_ctx};
use crate::state::{AppState, Deps, StateBuilder};

/// Qty-cut path.
pub const QTY_CUT: &str = "/v1/trades/{id}/qty-cut";
/// Settlements list path.
pub const SETTLEMENTS: &str = "/v1/settlements";
/// One settlement path.
pub const SETTLEMENT: &str = "/v1/settlements/{id}";
/// Notes list path.
pub const NOTES: &str = "/v1/notes";
/// One note path.
pub const NOTE: &str = "/v1/notes/{id}";
/// Note cancel path.
pub const NOTE_CANCEL: &str = "/v1/notes/{id}/cancel";
/// The paths `app.rs` mounts [`router`] at, one `route_service` each.
pub const PATHS: [&str; 6] = [QTY_CUT, SETTLEMENTS, SETTLEMENT, NOTES, NOTE, NOTE_CANCEL];

/// Sets the M38 slots from `d` (module doc); no I/O, the pools are lazy.
pub fn wire(b: &mut StateBuilder, d: &Deps) {
    #[cfg(feature = "postgres")]
    if let Some(pg) = &d.pg {
        let note_store = PgNoteStore::new(pg.reads().clone());
        b.set_note_service(Arc::new(Notes::new(
            d.db.clone(),
            d.settings.clone(),
            d.clock.clone(),
            note_store.clone(),
        )));
        match settle_config(d.settings.as_ref()) {
            Some(config) => {
                let ports = SettlePorts {
                    db: d.db.clone(),
                    settings: d.settings.clone(),
                    clock: d.clock.clone(),
                };
                let settle: Arc<dyn SettleService> = Arc::new(Settle::new(
                    ports,
                    note_store,
                    PgSettleStore::new(pg.reads().clone()),
                    TradeCutter::new(PgCutStore::new(pg.reads().clone())),
                    ledger_event_hash,
                    config,
                ));
                b.fill_late_settle_service(settle.clone());
                b.set_settle_service(settle);
            }
            None => eprintln!(
                "toolaah-core-bin: SettleService unset: no valid {BULLION_JID_KEY} / \
                 {DELIVERY_JID_KEY} setting"
            ),
        }
    }
    // Without the `postgres` feature there is no M38 store: both slots stay unset.
    #[cfg(not(feature = "postgres"))]
    let _ = (d, b);
}

/// The Settings key of the LKS Bullion group, where `settle_prem` asks are asked (FR-60, FR-126).
pub const BULLION_JID_KEY: &str = "fr60_bullion_jid";
/// The Settings key of the LKS Delivery group, where settlements are posted (FR-60, FR-128).
pub const DELIVERY_JID_KEY: &str = "fr60_delivery_jid";

/// Both settle jids, or `None` when either is missing, not a JSON string or empty after trim.
#[cfg(feature = "postgres")]
fn settle_config(settings: &dyn Settings) -> Option<SettleConfig> {
    let jid = |key: &str| {
        let value = settings.get(key).ok()?.value;
        serde_json::from_str::<String>(&value)
            .ok()
            .filter(|j| !j.trim().is_empty())
    };
    Some(SettleConfig {
        bullion_jid: jid(BULLION_JID_KEY)?,
        delivery_jid: jid(DELIVERY_JID_KEY)?,
    })
}

/// A router with exactly the 7 M25 notes routes over `AppState`; `auth` checks the bridge bearer on
/// the writes.
pub fn router(auth: Arc<dyn BridgeAuth>) -> Router<AppState> {
    Router::new()
        .route(QTY_CUT, post(qty_cut))
        .route(SETTLEMENTS, get(settlement_list))
        .route(SETTLEMENT, get(settlement_get))
        .route(NOTES, get(note_list))
        .route(NOTE, get(note_get).patch(note_edit))
        .route(NOTE_CANCEL, post(note_cancel))
        .layer(Extension(auth))
}

/// 202 `{ask}`: opens the `settle_prem` ask only (FR-5). The sender is `X-Actor`; a UI cut has no
/// cut msg id.
async fn qty_cut(
    State(s): State<AppState>,
    Extension(auth): Extension<Arc<dyn BridgeAuth>>,
    Path(params): Path<Vec<(String, String)>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Problem> {
    authorize(&headers, &*auth)?;
    let mut ctx = write_ctx(&headers, true)?;
    ctx.msg_id = None;
    let expected = if headers.contains_key(IF_MATCH) {
        Some(if_match(&headers)?)
    } else {
        None
    };
    let trade = TradeId::new(id_of(id_param(&params))?);
    let obj = object(&body)?;
    let mut fields = Vec::new();
    let qty = int_field(&obj, "qty", &mut fields);
    let sqoff = int_field(&obj, "sqoff_mcx_paise", &mut fields);
    if qty.is_some_and(|q| q <= 0) {
        fields.push(FieldErr::new("qty", "positive"));
    }
    let (Some(qty), Some(sqoff), true) = (qty, sqoff, fields.is_empty()) else {
        return Err(invalid("invalid qty cut", fields));
    };
    let cut = QtyCut {
        qty: Qty::from_e4(qty),
        sqoff_mcx_paise: Money::from_paise(sqoff),
    };
    let ask = settle(&s)?.qty_cut(&ctx, trade, expected, cut).await?;
    let body = json!({"ask": {"id": ask.id.get().to_string(), "q_no": ask.q_no}});
    Ok((StatusCode::ACCEPTED, Json(body)).into_response())
}

async fn settlement_list(State(s): State<AppState>) -> Result<Response, Problem> {
    let rows: Vec<Value> = settle(&s)?
        .settlement_list()
        .await?
        .iter()
        .map(settlement_json)
        .collect();
    Ok(Json(Value::Array(rows)).into_response())
}

async fn settlement_get(
    State(s): State<AppState>,
    Path(params): Path<Vec<(String, String)>>,
) -> Result<Response, Problem> {
    let id = SettlementId::new(id_of(id_param(&params))?);
    let row = settle(&s)?.settlement_get(id).await?;
    Ok(Json(settlement_json(&row)).into_response())
}

/// `?type=CN|DN&issuer=<int>&fy=<text>`; each is optional, any other key is ignored.
async fn note_list(
    State(s): State<AppState>,
    RawQuery(query): RawQuery,
) -> Result<Response, Problem> {
    let mut filter = NoteFilter::default();
    let mut fields = Vec::new();
    for (key, value) in query
        .iter()
        .flat_map(|q| q.split('&'))
        .filter_map(|pair| pair.split_once('='))
    {
        match key {
            "type" => match value {
                "CN" => filter.kind = Some(NoteKind::Cn),
                "DN" => filter.kind = Some(NoteKind::Dn),
                _ => fields.push(FieldErr::new("type", "enum")),
            },
            "issuer" => match value.parse() {
                Ok(v) => filter.issuer = Some(IssuerId::new(v)),
                Err(_) => fields.push(FieldErr::new("issuer", "integer")),
            },
            "fy" => filter.fy = Some(value.to_owned()),
            _ => {}
        }
    }
    if !fields.is_empty() {
        return Err(invalid("invalid note filter", fields));
    }
    let mut rows = Vec::new();
    for n in notes(&s)?.list(filter).await? {
        rows.push(note_json(&n)?);
    }
    Ok(Json(Value::Array(rows)).into_response())
}

/// 200 with the note and `ETag: <version>`.
async fn note_get(
    State(s): State<AppState>,
    Path(params): Path<Vec<(String, String)>>,
) -> Result<Response, Problem> {
    let id = NoteId::new(id_of(id_param(&params))?);
    let n = notes(&s)?.get(id).await?;
    Ok(with_etag(Json(note_json(&n)?).into_response(), n.version))
}

/// 200 with the new `-Rn` note and its `ETag`; the port supersedes the If-Match row.
async fn note_edit(
    State(s): State<AppState>,
    Extension(auth): Extension<Arc<dyn BridgeAuth>>,
    Path(params): Path<Vec<(String, String)>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Problem> {
    authorize(&headers, &*auth)?;
    let expected = if_match(&headers)?;
    let ctx = write_ctx(&headers, true)?;
    let id = NoteId::new(id_of(id_param(&params))?);
    let reason = reason(&body)?;
    let n = notes(&s)?.edit(&ctx, id, expected, reason).await?;
    Ok(with_etag(Json(note_json(&n)?).into_response(), n.version))
}

/// 200 with the CANCELLED reversal row. A `reason` is checked but not passed on: the M38 cancel
/// port takes none (paths/notes.yaml).
async fn note_cancel(
    State(s): State<AppState>,
    Extension(auth): Extension<Arc<dyn BridgeAuth>>,
    Path(params): Path<Vec<(String, String)>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Problem> {
    authorize(&headers, &*auth)?;
    let expected = if_match(&headers)?;
    let ctx = write_ctx(&headers, true)?;
    let id = NoteId::new(id_of(id_param(&params))?);
    reason(&body)?;
    let n = notes(&s)?.cancel(&ctx, id, expected).await?;
    Ok(Json(note_json(&n)?).into_response())
}

fn notes(s: &AppState) -> Result<Arc<dyn NoteService>, Problem> {
    s.ports
        .note_service
        .clone()
        .ok_or_else(|| Error::new(ErrorCode::Busy, "NoteService not wired").into())
}

fn settle(s: &AppState) -> Result<Arc<dyn SettleService>, Problem> {
    s.ports
        .settle_service
        .clone()
        .ok_or_else(|| Error::new(ErrorCode::Busy, "SettleService not wired").into())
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

fn id_of(raw: &str) -> Result<i64, Problem> {
    raw.parse()
        .map_err(|_| invalid("invalid id", vec![FieldErr::new("id", "integer")]))
}

/// A required string of i64 (00-contracts-api §1: no numbers on the wire for money or qty).
fn int_field(
    obj: &Map<String, Value>,
    name: &'static str,
    fields: &mut Vec<FieldErr>,
) -> Option<i64> {
    match obj.get(name) {
        None | Some(Value::Null) => {
            fields.push(FieldErr::new(name, "required"));
            None
        }
        Some(Value::String(text)) => match text.parse() {
            Ok(v) => Some(v),
            Err(_) => {
                fields.push(FieldErr::new(name, "integer"));
                None
            }
        },
        Some(_) => {
            fields.push(FieldErr::new(name, "string"));
            None
        }
    }
}

/// An empty body or `{reason?}`; `reason` must be a string when present.
fn reason(body: &Bytes) -> Result<Option<String>, Problem> {
    if body.is_empty() {
        return Ok(None);
    }
    match object(body)?.get("reason") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid(
            "invalid reason",
            vec![FieldErr::new("reason", "string")],
        )),
    }
}

fn date(d: IstDate) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// The note row with the 14 FR-127 fields (paths/notes.yaml).
fn note_json(n: &Note) -> Result<Value, Problem> {
    let source = match n.source {
        Source::Wa => "wa",
        Source::Ui => "ui",
        Source::System => "system",
        _ => return Err(Error::new(ErrorCode::Internal, "unknown note source").into()),
    };
    Ok(json!({
        "id": n.id.get(),
        "issuer_id": n.issuer.get(),
        "fy": n.fy,
        "settlement_id": n.settlement_id.map(SettlementId::get),
        "version": n.version.get(),
        "supersedes_note_id": n.supersedes.map(NoteId::get),
        "reverses_note_id": n.reverses.map(NoteId::get),
        "note_date": date(n.note_date),
        "type": match n.kind {
            NoteKind::Cn => "CN",
            NoteKind::Dn => "DN",
        },
        "party_id": n.party.get(),
        "booking_serial": n.booking_serial,
        "reason": n.reason,
        "qty": n.qty.e4().to_string(),
        "booked_mcx_paise": n.booked_mcx.paise().to_string(),
        "sqoff_mcx_paise": n.sqoff_mcx.paise().to_string(),
        "diff_paise_per_kg": n.diff_per_kg.paise().to_string(),
        "amount_rupee": n.amount_rupee.to_string(),
        "direction": match n.direction {
            NoteDirection::Receivable => "RECEIVABLE",
            NoteDirection::Payable => "PAYABLE",
        },
        "source": source,
        "note_number": n.note_number,
        "status": match n.status {
            NoteStatus::Issued => "ISSUED",
            NoteStatus::Superseded => "SUPERSEDED",
            NoteStatus::Cancelled => "CANCELLED",
        },
    }))
}

/// The settlement row (paths/notes.yaml); `settle_dup_key` stays internal.
fn settlement_json(s: &Settlement) -> Value {
    json!({
        "id": s.id.get(),
        "trade_id": s.trade_id.get(),
        "ask_id": s.ask_id.get().to_string(),
        "cut_msg_id": s.cut_msg_id,
        "qty": s.qty.e4().to_string(),
        "sell_net_paise": s.sell_net.paise().to_string(),
        "buyback_net_paise": s.buyback_net.paise().to_string(),
        "diff_paise_per_kg": s.diff_per_kg.paise().to_string(),
        "sqoff_mcx_paise": s.sqoff_mcx.paise().to_string(),
        "amount_rupee": s.amount_rupee.to_string(),
        "trade_version": s.trade_version.get(),
        "dup_ord": s.dup_ord,
        "today_ist": date(s.today_ist),
        "at_unix_micros": s.at.unix_micros().to_string(),
    })
}
