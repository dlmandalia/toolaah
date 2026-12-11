//! M25 delivery route (CR-049): `POST /deliveries` (contracts/openapi/paths/delivery.yaml
//! createDelivery; 04-lld/00-contracts-api §4), one call on the M18 `DeliveryService::handover`.
//!
//! Body `{allocations: [int64, ...] (min 1), delivery_date: YYYY-MM-DD}`; 200 echoes it. Every
//! request error is answered before the port is called. `extra_short` stays with the WA flow; it
//! is not a route.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{FromRef, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::{Map, Value, json};
use toolaah_ports::{DeliveryService, FieldErr, IstDate};
use toolaah_types::AllocationId;

use super::alloc::ist_date;
use super::stock::{invalid, json_object, problem, trace_id, write_ctx};

/// Routes relative to the `/v1` base (paths/delivery.yaml).
pub fn router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    Arc<dyn DeliveryService>: FromRef<S>,
{
    Router::new().route("/deliveries", post(create_delivery))
}

async fn create_delivery(
    State(svc): State<Arc<dyn DeliveryService>>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let trace = trace_id(&headers);
    let mut errs = Vec::new();
    let ctx = write_ctx(&headers, &mut errs);
    let handover = match json_object(&headers, body, &mut errs) {
        Ok(obj) => obj.and_then(|obj| handover(&obj, &mut errs)),
        Err(resp) => return *resp,
    };
    match (ctx, handover) {
        (Some(ctx), Some((allocations, date))) if errs.is_empty() => {
            let ids: Vec<i64> = allocations.iter().map(|a| a.get()).collect();
            match svc.handover(&ctx, allocations, date).await {
                Ok(()) => Json(json!({
                    "allocations": ids,
                    "delivery_date": format!("{:04}-{:02}-{:02}", date.year, date.month, date.day),
                }))
                .into_response(),
                Err(err) => problem(&err, &trace),
            }
        }
        _ => invalid(errs, &trace),
    }
}

/// `allocations` in request order and `delivery_date`; every bad field is listed.
fn handover(
    obj: &Map<String, Value>,
    errs: &mut Vec<FieldErr>,
) -> Option<(Vec<AllocationId>, IstDate)> {
    let allocations = allocations(obj, errs);
    let date = match obj.get("delivery_date") {
        Some(Value::String(raw)) => {
            let date = ist_date(raw);
            if date.is_none() {
                errs.push(FieldErr::new("delivery_date", "format"));
            }
            date
        }
        Some(_) => {
            errs.push(FieldErr::new("delivery_date", "type"));
            None
        }
        None => {
            errs.push(FieldErr::new("delivery_date", "required"));
            None
        }
    };
    Some((allocations?, date?))
}

/// `allocations`: at least one int64 id (paths/delivery.yaml; sql/0003 `allocation.id`).
fn allocations(obj: &Map<String, Value>, errs: &mut Vec<FieldErr>) -> Option<Vec<AllocationId>> {
    let items = match obj.get("allocations") {
        Some(Value::Array(items)) => items,
        Some(_) => {
            errs.push(FieldErr::new("allocations", "type"));
            return None;
        }
        None => {
            errs.push(FieldErr::new("allocations", "required"));
            return None;
        }
    };
    if items.is_empty() {
        errs.push(FieldErr::new("allocations", "minItems"));
        return None;
    }
    let before = errs.len();
    let ids: Vec<AllocationId> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let id = item.as_i64().map(AllocationId::new);
            if id.is_none() {
                errs.push(FieldErr::new(format!("allocations[{i}]"), "type"));
            }
            id
        })
        .collect();
    (errs.len() == before).then_some(ids)
}
