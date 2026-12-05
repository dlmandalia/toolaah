//! ORDER: 90
//! Wires the clerk side of the booking posts (U2.48; 04-lld/08-delta-v042-api.md §2;
//! paths/booking_post.yaml; FR-143, FR-144, FR-146, FR-148, FR-149): `GET /booking-posts/held`,
//! `POST /booking-posts/{id}/{resend,mark-sent,drop}` and `GET /booking-posts/alerts`, relative to
//! `/v1`.
//!
//! Each handler checks the request, then makes one call through the [`BookingPostApi`] seam;
//! which state allows which action, the version CAS, F6 revalidation, audit and alert retirement
//! stay in U2.47 (`toolaah_outbox::booking_post`). The three POSTs need `Idempotency-Key`,
//! `X-Source: ui` and a non-blank `X-Actor`, else 422 / 1001 before any call; the version is the
//! body `expected_version`.
//! Mark-sent without `seen_in_group: true` is 400 / 2016 with no call; the user is the `X-Actor`
//! header, never a body field, and the time is the injected `Clock::now_utc`. `F6Conflict` is
//! 200 `ACKED`. 2014-2016 are not in contracts/errors.toml yet, so their problem bodies are built
//! here from the U2.47 numbers; every other code goes through `Problem`. The SSE `events` route,
//! the digest route, the adapter's reads and the app mount are missing (evidence/U2.48/defects.md).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::body::Bytes;
use axum::extract::{FromRef, Path, RawQuery, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Map, Value, json};
use toolaah_api::edge::Problem;
use toolaah_clock::{Clock, IstDate, Mono, Sleep, UtcTime};
use toolaah_outbox::booking_post::txn::ack_post::AckOutcome;
use toolaah_outbox::booking_post::txn::clerk::{self, ClerkOutcome, MarkSent};
use toolaah_outbox::booking_post::{
    BookingPostError, BookingPostId, BookingPostStore, BpState, CODE_BULLION_PINNED,
    CODE_SEEN_REQUIRED, CODE_STATE,
};
use toolaah_ports::{Error, ErrorCode, FieldErr, Source};
use toolaah_types::Version;

use super::contacts::{invalid, object, write_ctx};
use crate::state::{Deps, StateBuilder};

/// Most rows `GET /booking-posts/held` returns (api §2).
pub const MAX_HELD: usize = 500;

/// Boxed `Send` future of a [`BookingPostApi`] call.
pub type PostFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, PostError>> + Send + 'a>>;

/// A refused [`BookingPostApi`] call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PostError {
    /// No booking post with that id (404 / 1003).
    NotFound,
    /// A U2.47 error (api §4).
    Post(BookingPostError),
}

impl From<BookingPostError> for PostError {
    fn from(e: BookingPostError) -> PostError {
        PostError::Post(e)
    }
}

/// A clerk action a held row offers (paths/booking_post.yaml `actions[]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Resend,
    MarkSent,
    Drop,
}

impl Action {
    /// The wire value.
    pub const fn as_str(self) -> &'static str {
        match self {
            Action::Resend => "resend",
            Action::MarkSent => "mark_sent",
            Action::Drop => "drop",
        }
    }
}

/// One row of `GET /booking-posts/held`; `actions` come from U2.47 as they are. `version` is the
/// `expected_version` a clerk write needs; the api §2 row lacks it (evidence/U2.48/defects.md).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldRow {
    pub id: BookingPostId,
    pub state: BpState,
    pub age_s: u64,
    pub auto_attempts: u8,
    pub manual_resends: u32,
    pub version: Version,
    pub last_reason: Option<String>,
    pub actions: Vec<Action>,
}

/// `GET /booking-posts/alerts`: live alert counts and the oldest live alert age.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alerts {
    pub held: u64,
    pub send_unknown: u64,
    pub unhanded_60s: u64,
    pub oldest_age_s: u64,
}

/// The U2.47 logic behind the routes, one method per route.
pub trait BookingPostApi: Send + Sync {
    /// Rows in HELD_UNPOSTED, SEND_UNKNOWN and ACKED, or only `state`, oldest first.
    fn held(&self, state: Option<BpState>) -> PostFut<'_, Vec<HeldRow>>;
    /// Resend from SEND_UNKNOWN or HELD_UNPOSTED.
    fn resend(&self, id: BookingPostId, expected: Version) -> PostFut<'_, ClerkOutcome>;
    /// Human-ack by `req.user` at `at`.
    fn mark_sent(
        &self,
        req: MarkSent,
        at: UtcTime,
        note: Option<String>,
    ) -> PostFut<'_, AckOutcome>;
    /// Drop from SEND_UNKNOWN or HELD_UNPOSTED.
    fn drop_post(
        &self,
        id: BookingPostId,
        expected: Version,
        reason: String,
    ) -> PostFut<'_, ClerkOutcome>;
    /// Live alert counts.
    fn alerts(&self) -> PostFut<'_, Alerts>;
}

/// [`BookingPostApi`] over the U2.47 clerk txns, one txn per call.
pub struct Clerk<S> {
    store: Arc<S>,
    clock: Arc<dyn Clock>,
}

impl<S> Clerk<S> {
    /// The adapter over `store`; `clock` serves the calls `mark_sent` makes besides `now_utc`.
    pub fn new(store: Arc<S>, clock: Arc<dyn Clock>) -> Clerk<S> {
        Clerk { store, clock }
    }
}

/// `clock` with `now_utc` fixed at the handler's time, so U2.47 audits that instant.
struct At<'a> {
    at: UtcTime,
    clock: &'a dyn Clock,
}

impl Clock for At<'_> {
    fn now_utc(&self) -> UtcTime {
        self.at
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.at)
    }

    fn monotonic(&self) -> Mono {
        self.clock.monotonic()
    }

    fn sleep_until(&self, deadline: Mono) -> Sleep {
        self.clock.sleep_until(deadline)
    }
}

/// U2.47 reports a missing row as the `bp_missing` guard.
fn missing(e: BookingPostError) -> PostError {
    match e {
        BookingPostError::Guard("bp_missing") => PostError::NotFound,
        e => PostError::Post(e),
    }
}

impl<S: BookingPostStore + 'static> BookingPostApi for Clerk<S> {
    /// U2.47 exports no held-list read (evidence/U2.48/defects.md).
    fn held(&self, _: Option<BpState>) -> PostFut<'_, Vec<HeldRow>> {
        Box::pin(async { Err(BookingPostError::Db(ErrorCode::Internal).into()) })
    }

    fn resend(&self, id: BookingPostId, expected: Version) -> PostFut<'_, ClerkOutcome> {
        Box::pin(async move {
            let store = &*self.store;
            let mut tx = store.begin().await?;
            let out = clerk::resend(store, &mut tx, id, expected)
                .await
                .map_err(missing)?;
            store.commit(tx).await?;
            Ok(out)
        })
    }

    /// U2.47 takes no note (evidence/U2.48/defects.md).
    fn mark_sent(
        &self,
        req: MarkSent,
        at: UtcTime,
        _note: Option<String>,
    ) -> PostFut<'_, AckOutcome> {
        Box::pin(async move {
            let store = &*self.store;
            let clock = At {
                at,
                clock: &*self.clock,
            };
            let mut tx = store.begin().await?;
            let out = clerk::mark_sent(store, &mut tx, &clock, req)
                .await
                .map_err(missing)?;
            store.commit(tx).await?;
            Ok(out)
        })
    }

    /// U2.47 takes no drop reason (evidence/U2.48/defects.md).
    fn drop_post(
        &self,
        id: BookingPostId,
        expected: Version,
        _reason: String,
    ) -> PostFut<'_, ClerkOutcome> {
        Box::pin(async move {
            let store = &*self.store;
            let mut tx = store.begin().await?;
            let out = clerk::drop(store, &mut tx, id, expected)
                .await
                .map_err(missing)?;
            store.commit(tx).await?;
            Ok(out)
        })
    }

    /// U2.47 exports no alert-count read (evidence/U2.48/defects.md).
    fn alerts(&self) -> PostFut<'_, Alerts> {
        Box::pin(async { Err(BookingPostError::Db(ErrorCode::Internal).into()) })
    }
}

/// Sets no slot: `StateBuilder` has no booking-post or router slot (evidence/U2.48/defects.md).
pub fn wire(b: &mut StateBuilder, d: &Deps) {
    let _ = (b, d);
}

/// Routes relative to the `/v1` base (paths/booking_post.yaml, UI half).
pub fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    Arc<dyn BookingPostApi>: FromRef<S>,
    Arc<dyn Clock>: FromRef<S>,
{
    Router::new()
        .route("/booking-posts/held", get(held))
        .route("/booking-posts/alerts", get(alerts))
        .route("/booking-posts/{id}/resend", post(resend))
        .route("/booking-posts/{id}/mark-sent", post(mark_sent))
        .route("/booking-posts/{id}/drop", post(drop_post))
}

/// A refusal on its way out: a `Problem`, or a 2014-2016 body built here.
struct Refusal(Box<Response>);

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

impl From<PostError> for Refusal {
    fn from(e: PostError) -> Refusal {
        let e = match e {
            PostError::NotFound => return not_found(),
            PostError::Post(e) => e,
        };
        // A guard names an internal trigger or rule; the body gets a generic detail.
        let detail = match e {
            BookingPostError::Guard(_) => "booking guard tripped".to_owned(),
            _ => e.to_string(),
        };
        let err = match e {
            BookingPostError::State { .. }
            | BookingPostError::NotPresend
            | BookingPostError::Guard(_) => {
                return booking_problem(409, "BOOKING_POST_STATE", CODE_STATE, detail);
            }
            BookingPostError::BullionPinned => {
                return booking_problem(409, "BULLION_JID_PINNED", CODE_BULLION_PINNED, detail);
            }
            BookingPostError::SeenRequired => return seen_required(),
            BookingPostError::Version => Error::new(ErrorCode::VersionStale, detail),
            BookingPostError::Db(code) => Error::new(code, detail),
            BookingPostError::F6Conflict { ask_id } => {
                let mut err = Error::new(ErrorCode::DuplicateHeld, detail);
                err.ask_id = Some(ask_id);
                err
            }
        };
        Problem::from(err).into()
    }
}

fn not_found() -> Refusal {
    Problem::from(Error::new(ErrorCode::NotFound, "booking post not found")).into()
}

fn seen_required() -> Refusal {
    booking_problem(
        400,
        "CLERK_SEEN_REQUIRED",
        CODE_SEEN_REQUIRED,
        "mark-sent needs seen_in_group: true".to_owned(),
    )
}

/// Per-process counter for the `trace_id` of the bodies built here.
static TRACE: AtomicU64 = AtomicU64::new(1);

/// RFC 9457 body for a 04-lld/00-error-codes-2.md code `errors.toml` does not list yet.
fn booking_problem(status: u16, code: &'static str, code_num: u16, detail: String) -> Refusal {
    let trace = TRACE.fetch_add(1, Ordering::Relaxed);
    let body = json!({
        "type": format!("urn:toolaah:err:{code}"),
        "title": code,
        "status": status,
        "code": code,
        "code_num": code_num,
        "detail": detail,
        "fields": [],
        "trace_id": format!("bp-{trace}"),
    });
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut res = (status, Json(body)).into_response();
    res.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/problem+json"),
    );
    Refusal(Box::new(res))
}

/// `?state=` when it is one of the three held states; anything else is 422 / 1001.
fn state_filter(query: Option<&str>) -> Result<Option<BpState>, Problem> {
    let Some(raw) = query
        .into_iter()
        .flat_map(|q| q.split('&'))
        .find_map(|pair| pair.strip_prefix("state="))
    else {
        return Ok(None);
    };
    match BpState::parse(raw) {
        Some(s @ (BpState::HeldUnposted | BpState::SendUnknown | BpState::Acked)) => Ok(Some(s)),
        _ => Err(invalid(
            "invalid state",
            vec![FieldErr::new("state", "enum")],
        )),
    }
}

async fn held(
    State(api): State<Arc<dyn BookingPostApi>>,
    RawQuery(query): RawQuery,
) -> Result<Response, Refusal> {
    let state = state_filter(query.as_deref())?;
    let rows: Vec<Value> = api
        .held(state)
        .await?
        .iter()
        .take(MAX_HELD)
        .map(|r| {
            json!({
                "id": r.id.get(),
                "state": r.state.as_str(),
                "age_s": r.age_s,
                "auto_attempts": r.auto_attempts,
                "manual_resends": r.manual_resends,
                "version": r.version.get(),
                "last_reason": r.last_reason,
                "actions": r.actions.iter().map(|a| a.as_str()).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(Json(Value::Array(rows)).into_response())
}

async fn alerts(State(api): State<Arc<dyn BookingPostApi>>) -> Result<Response, Refusal> {
    let a = api.alerts().await?;
    Ok(Json(json!({
        "held": a.held,
        "send_unknown": a.send_unknown,
        "unhanded_60s": a.unhanded_60s,
        "oldest_age_s": a.oldest_age_s,
    }))
    .into_response())
}

/// Write headers, the path id and the body of a clerk action; a non-integer id is 404 / 1003.
/// Clerk actions are UI only and need a user for the FR-148 audit: any other `X-Source`, or a
/// blank `X-Actor`, is 422 / 1001.
fn action_input(
    headers: &HeaderMap,
    id: &str,
    body: &Bytes,
) -> Result<(String, BookingPostId, Map<String, Value>, Version), Refusal> {
    let ctx = write_ctx(headers, true)?;
    if ctx.source != Source::Ui {
        return Err(invalid(
            "clerk actions are UI only",
            vec![FieldErr::new("X-Source", "enum")],
        )
        .into());
    }
    if ctx.actor.trim().is_empty() {
        return Err(invalid(
            "X-Actor is required",
            vec![FieldErr::new("X-Actor", "required")],
        )
        .into());
    }
    let Ok(id) = id.parse() else {
        return Err(not_found());
    };
    let obj = object(body)?;
    let expected = obj
        .get("expected_version")
        .and_then(Value::as_i64)
        .filter(|v| *v >= 1)
        .and_then(|v| i32::try_from(v).ok())
        .map(Version::new)
        .ok_or_else(|| {
            invalid(
                "invalid expected_version",
                vec![FieldErr::new("expected_version", "integer")],
            )
        })?;
    Ok((ctx.actor, BookingPostId::new(id), obj, expected))
}

/// 200 `{state}` of a resend or drop.
fn clerk_reply(out: ClerkOutcome) -> Response {
    let state = match out {
        ClerkOutcome::Resent { .. } => BpState::Sending,
        ClerkOutcome::Dropped { .. } => BpState::Dropped,
        ClerkOutcome::NoOp { state, .. } => state,
    };
    Json(json!({"state": state.as_str()})).into_response()
}

async fn resend(
    State(api): State<Arc<dyn BookingPostApi>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    let (_, id, _, expected) = action_input(&headers, &id, &body)?;
    Ok(clerk_reply(api.resend(id, expected).await?))
}

async fn mark_sent(
    State(api): State<Arc<dyn BookingPostApi>>,
    State(clock): State<Arc<dyn Clock>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    let (user, id, obj, expected) = action_input(&headers, &id, &body)?;
    let note = match obj.get("note") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => {
            return Err(invalid("invalid note", vec![FieldErr::new("note", "string")]).into());
        }
    };
    if obj.get("seen_in_group") != Some(&Value::Bool(true)) {
        return Err(seen_required());
    }
    let req = MarkSent {
        id,
        expected_version: expected,
        user,
        seen_in_group: true,
    };
    let (state, trade_id) = match api.mark_sent(req, clock.now_utc(), note).await {
        Ok(AckOutcome::Posted { trade_id, .. }) => (BpState::Posted, Some(trade_id)),
        Ok(AckOutcome::F6Conflict { .. })
        | Err(PostError::Post(BookingPostError::F6Conflict { .. })) => (BpState::Acked, None),
        Ok(AckOutcome::Replay {
            state, trade_id, ..
        }) => (state, trade_id),
        Ok(AckOutcome::Unlinked) => {
            let err = Error::new(ErrorCode::Internal, "mark-sent answered unlinked");
            return Err(Problem::from(err).into());
        }
        Err(e) => return Err(e.into()),
    };
    let mut body = json!({"state": state.as_str()});
    if let Some(trade_id) = trade_id {
        body["trade_id"] = json!(trade_id.get());
    }
    Ok(Json(body).into_response())
}

async fn drop_post(
    State(api): State<Arc<dyn BookingPostApi>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, Refusal> {
    let (_, id, obj, expected) = action_input(&headers, &id, &body)?;
    let Some(reason) = obj
        .get("reason")
        .and_then(Value::as_str)
        .filter(|r| !r.trim().is_empty())
    else {
        return Err(invalid(
            "reason is required",
            vec![FieldErr::new("reason", "required")],
        )
        .into());
    };
    Ok(clerk_reply(
        api.drop_post(id, expected, reason.to_owned()).await?,
    ))
}
