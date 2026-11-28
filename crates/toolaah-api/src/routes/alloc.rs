//! M25 allotment routes (U1.61): `POST /allotments/run` and `POST /allotments/manual`
//! (contracts/openapi/paths/alloc.yaml), each one call on the M12 `AllocService` port.
//!
//! The manual route is Path B (FR-112): the raw body is the xlsx, capped at 10 MiB here, and
//! passed to `path_b` unread. Per-bar checks belong to the service (U1.25).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::future::poll_fn;
use std::pin::pin;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::{Body, Bytes, HttpBody};
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, FromRef, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::{Map, Value, json};
use toolaah_ports::{AllocService, AllotRun, Error, FieldErr, IstDate, Plan};
use toolaah_types::PartyId;

use super::stock::{invalid, json_object, problem, too_large, trace_id, write_ctx};

/// Path B upload cap: 10 MiB (ADR-013; errors.toml 1004).
const XLSX_MAX: usize = 10 * 1024 * 1024;

/// Routes relative to the `/v1` base (paths/alloc.yaml).
pub fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    Arc<dyn AllocService>: FromRef<S>,
{
    Router::new()
        .route("/allotments/run", post(run_allotment))
        .route(
            "/allotments/manual",
            post(upload_manual).layer(DefaultBodyLimit::disable()),
        )
}

async fn run_allotment(
    State(svc): State<Arc<dyn AllocService>>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let trace = trace_id(&headers);
    let mut errs = Vec::new();
    let ctx = write_ctx(&headers, &mut errs);
    let run = match json_object(&headers, body, &mut errs) {
        Ok(obj) => obj.and_then(|obj| allot_run(&obj, &mut errs)),
        Err(resp) => return *resp,
    };
    match (ctx, run) {
        (Some(ctx), Some(run)) if errs.is_empty() => reply(svc.commit(&ctx, run).await, &trace),
        _ => invalid(errs, &trace),
    }
}

async fn upload_manual(
    State(svc): State<Arc<dyn AllocService>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let trace = trace_id(&headers);
    let mut errs = Vec::new();
    let ctx = write_ctx(&headers, &mut errs);
    let xlsx = match read_capped(body).await {
        Ok(Some(xlsx)) => Some(xlsx),
        Ok(None) => return too_large(&trace),
        Err(()) => {
            errs.push(FieldErr::new("body", "read"));
            None
        }
    };
    if xlsx.as_ref().is_some_and(Vec::is_empty) {
        errs.push(FieldErr::new("body", "required"));
    }
    match (ctx, xlsx) {
        (Some(ctx), Some(xlsx)) if errs.is_empty() => reply(svc.path_b(&ctx, xlsx).await, &trace),
        _ => invalid(errs, &trace),
    }
}

/// Reads the body up to `XLSX_MAX` bytes; `Ok(None)` as soon as it goes past the cap.
async fn read_capped(body: Body) -> Result<Option<Vec<u8>>, ()> {
    let mut body = pin!(body);
    let mut buf = Vec::new();
    while let Some(frame) = poll_fn(|cx| body.as_mut().poll_frame(cx)).await {
        let Ok(data) = frame.map_err(|_| ())?.into_data() else {
            continue;
        };
        if buf.len() + data.len() > XLSX_MAX {
            return Ok(None);
        }
        buf.extend_from_slice(&data);
    }
    Ok(Some(buf))
}

/// `{date: YYYY-MM-DD, party: int64, peti: 1..=u32::MAX}` (paths/alloc.yaml).
fn allot_run(obj: &Map<String, Value>, errs: &mut Vec<FieldErr>) -> Option<AllotRun> {
    let date = match obj.get("date") {
        Some(Value::String(raw)) => {
            let date = ist_date(raw);
            if date.is_none() {
                errs.push(FieldErr::new("date", "format"));
            }
            date
        }
        Some(_) => {
            errs.push(FieldErr::new("date", "type"));
            None
        }
        None => {
            errs.push(FieldErr::new("date", "required"));
            None
        }
    };
    let party = match obj.get("party") {
        Some(v) => {
            let party = v.as_i64();
            if party.is_none() {
                errs.push(FieldErr::new("party", "type"));
            }
            party
        }
        None => {
            errs.push(FieldErr::new("party", "required"));
            None
        }
    };
    let peti = match obj.get("peti") {
        Some(v) => match (v.as_u64(), v.as_i64()) {
            (Some(n), _) => match u32::try_from(n) {
                Ok(0) => {
                    errs.push(FieldErr::new("peti", "minimum"));
                    None
                }
                Ok(n) => Some(n),
                Err(_) => {
                    errs.push(FieldErr::new("peti", "maximum"));
                    None
                }
            },
            (None, Some(_)) => {
                errs.push(FieldErr::new("peti", "minimum"));
                None
            }
            (None, None) => {
                errs.push(FieldErr::new("peti", "type"));
                None
            }
        },
        None => {
            errs.push(FieldErr::new("peti", "required"));
            None
        }
    };
    Some(AllotRun::new(date?, PartyId::new(party?), peti?))
}

/// A real calendar date written exactly `YYYY-MM-DD`.
fn ist_date(raw: &str) -> Option<IstDate> {
    let bytes = raw.as_bytes();
    let shaped = bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            _ => b.is_ascii_digit(),
        });
    if !shaped {
        return None;
    }
    let year: i32 = raw.get(0..4)?.parse().ok()?;
    let month: u8 = raw.get(5..7)?.parse().ok()?;
    let day: u8 = raw.get(8..10)?.parse().ok()?;
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (1..=days)
        .contains(&day)
        .then_some(IstDate { year, month, day })
}

/// The plan as `{lines: [{bar_id, trade_id, pinned}]}`, or the service error as problem+json.
fn reply(result: Result<Plan, Error>, trace: &str) -> Response {
    match result {
        Ok(plan) => {
            let lines: Vec<Value> = plan
                .lines
                .iter()
                .map(|l| {
                    json!({
                        "bar_id": l.bar_id.get(),
                        "trade_id": l.trade_id.get(),
                        "pinned": l.pinned,
                    })
                })
                .collect();
            Json(json!({ "lines": lines })).into_response()
        }
        Err(err) => problem(&err, trace),
    }
}
