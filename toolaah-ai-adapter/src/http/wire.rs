//! `/v1/extract` wire shapes (contracts/openapi/paths/extract.yaml).
//!
//! The body is read field by field from a `serde_json::Value` so each failure names
//! its `{path, rule}` (04-lld/00-error-codes §1). Unknown fields are ignored.

use std::borrow::Cow;

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use toolaah_ports::{
    AttemptOutcome, ChainStep, ExtractAttempt, ExtractRequest, ExtractResponse, ExtractStatus,
    FieldErr,
};

/// Chain length bounds (paths/extract.yaml `chain.minItems`, `chain.maxItems`).
const CHAIN_MIN: usize = 1;
const CHAIN_MAX: usize = 4;

/// Reads a request body; `Err` lists every failing field.
pub(super) fn request(body: &[u8]) -> Result<ExtractRequest, Vec<FieldErr>> {
    let value: Value =
        serde_json::from_slice(body).map_err(|_| vec![FieldErr::new("body", "json")])?;
    let Value::Object(obj) = value else {
        return Err(vec![FieldErr::new("body", "type")]);
    };
    let mut errs = Vec::new();
    let job = string(&obj, "job", &mut errs);
    let prompt_ver = string(&obj, "prompt_ver", &mut errs);
    let schema_ver = string(&obj, "schema_ver", &mut errs);
    let input = object_text(&obj, "input", &mut errs);
    let ctx = object_text(&obj, "ctx", &mut errs);
    let chain = chain(&obj, &mut errs);
    let claim_key = string(&obj, "claim_key", &mut errs);
    let attempt_id = int(obj.get("attempt_id"), "attempt_id", 1, &mut errs)
        .and_then(|n| fits::<i32>(n, "attempt_id", &mut errs));
    let cloud_window_ms = int(obj.get("cloud_window_ms"), "cloud_window_ms", 0, &mut errs)
        .and_then(|n| fits::<u32>(n, "cloud_window_ms", &mut errs));
    let local_deadline_ms = int(
        obj.get("local_deadline_ms"),
        "local_deadline_ms",
        0,
        &mut errs,
    )
    .and_then(|n| fits::<u32>(n, "local_deadline_ms", &mut errs));

    match (
        job,
        prompt_ver,
        schema_ver,
        input,
        ctx,
        chain,
        claim_key,
        attempt_id,
        cloud_window_ms,
        local_deadline_ms,
    ) {
        (
            Some(job),
            Some(prompt_ver),
            Some(schema_ver),
            Some(input),
            Some(ctx),
            Some(chain),
            Some(claim_key),
            Some(attempt_id),
            Some(cloud_window_ms),
            Some(local_deadline_ms),
        ) if errs.is_empty() => {
            let mut req = ExtractRequest::default();
            req.job = job;
            req.prompt_ver = prompt_ver;
            req.schema_ver = schema_ver;
            req.input = input;
            req.ctx = ctx;
            req.chain = chain;
            req.claim_key = claim_key;
            req.attempt_id = attempt_id;
            req.cloud_window_ms = cloud_window_ms;
            req.local_deadline_ms = local_deadline_ms;
            Ok(req)
        }
        _ => Err(errs),
    }
}

/// A present, non-null field, or a `required` error.
fn present<'a>(
    v: Option<&'a Value>,
    path: impl Into<Cow<'static, str>>,
    errs: &mut Vec<FieldErr>,
) -> Option<&'a Value> {
    match v {
        Some(Value::Null) | None => {
            errs.push(FieldErr::new(path, "required"));
            None
        }
        Some(v) => Some(v),
    }
}

fn string(obj: &Map<String, Value>, key: &'static str, errs: &mut Vec<FieldErr>) -> Option<String> {
    match present(obj.get(key), key, errs)? {
        Value::String(s) => Some(s.clone()),
        _ => {
            errs.push(FieldErr::new(key, "type"));
            None
        }
    }
}

/// A JSON object field as compact object text.
fn object_text(
    obj: &Map<String, Value>,
    key: &'static str,
    errs: &mut Vec<FieldErr>,
) -> Option<String> {
    let v = present(obj.get(key), key, errs)?;
    match v {
        Value::Object(_) => match serde_json::to_string(v) {
            Ok(text) => Some(text),
            Err(_) => {
                errs.push(FieldErr::new(key, "type"));
                None
            }
        },
        _ => {
            errs.push(FieldErr::new(key, "type"));
            None
        }
    }
}

/// An integer at or above `min`; wider than any target so range checks come after.
fn int(
    v: Option<&Value>,
    path: impl Into<Cow<'static, str>> + Clone,
    min: i128,
    errs: &mut Vec<FieldErr>,
) -> Option<i128> {
    let v = present(v, path.clone(), errs)?;
    let n = v
        .as_i64()
        .map(i128::from)
        .or_else(|| v.as_u64().map(i128::from));
    match n {
        Some(n) if n < min => {
            errs.push(FieldErr::new(path, "minimum"));
            None
        }
        Some(n) => Some(n),
        None => {
            errs.push(FieldErr::new(path, "type"));
            None
        }
    }
}

/// `n` narrowed to `T`, or a `maximum` error.
fn fits<T: TryFrom<i128>>(
    n: i128,
    path: impl Into<Cow<'static, str>>,
    errs: &mut Vec<FieldErr>,
) -> Option<T> {
    match T::try_from(n) {
        Ok(v) => Some(v),
        Err(_) => {
            errs.push(FieldErr::new(path, "maximum"));
            None
        }
    }
}

/// `chain[]` in the order received; nothing is reordered, filtered or defaulted (FR-13).
fn chain(obj: &Map<String, Value>, errs: &mut Vec<FieldErr>) -> Option<Vec<ChainStep>> {
    let Value::Array(items) = present(obj.get("chain"), "chain", errs)? else {
        errs.push(FieldErr::new("chain", "type"));
        return None;
    };
    if items.len() < CHAIN_MIN {
        errs.push(FieldErr::new("chain", "minItems"));
        return None;
    }
    if items.len() > CHAIN_MAX {
        errs.push(FieldErr::new("chain", "maxItems"));
        return None;
    }
    let before = errs.len();
    let mut steps = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let Value::Object(step) = item else {
            errs.push(FieldErr::new(format!("chain[{i}]"), "type"));
            continue;
        };
        let provider_path = format!("chain[{i}].provider");
        let provider = match present(step.get("provider"), provider_path.clone(), errs) {
            Some(Value::String(s)) if s.is_empty() => {
                errs.push(FieldErr::new(provider_path, "minLength"));
                None
            }
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => {
                errs.push(FieldErr::new(provider_path, "type"));
                None
            }
            None => None,
        };
        let cap_path = format!("chain[{i}].cap_ms");
        let cap_ms = match step.get("cap_ms") {
            None => {
                errs.push(FieldErr::new(cap_path, "required"));
                continue;
            }
            Some(Value::Null) => None,
            Some(v) => {
                int(Some(v), cap_path.clone(), 1, errs).and_then(|n| fits::<u32>(n, cap_path, errs))
            }
        };
        if let Some(provider) = provider {
            steps.push(ChainStep::new(provider, cap_ms));
        }
    }
    (errs.len() == before).then_some(steps)
}

/// The 200 body with all seven keys; `None` when the port's response cannot be
/// written as extract.yaml says (`json` not an object, or an unknown variant).
pub(super) fn response(resp: &ExtractResponse) -> Option<Value> {
    let status = match resp.status {
        ExtractStatus::Ok => "ok",
        ExtractStatus::Exhausted => "exhausted",
        _ => return None,
    };
    let json = match &resp.json {
        Some(text) => match serde_json::from_str::<Value>(text) {
            Ok(obj @ Value::Object(_)) => obj,
            _ => return None,
        },
        None => Value::Null,
    };
    let attempts = resp
        .attempts
        .iter()
        .map(attempt)
        .collect::<Option<Vec<Value>>>()?;
    Some(json!({
        "status": status,
        "json": json,
        "provider": resp.provider,
        "model": resp.model,
        "latency_ms": resp.latency_ms,
        "queue_ms": resp.queue_ms,
        "attempts": attempts,
    }))
}

fn attempt(a: &ExtractAttempt) -> Option<Value> {
    let outcome = match a.outcome {
        AttemptOutcome::Ok => "ok",
        AttemptOutcome::Timeout => "timeout",
        AttemptOutcome::Limit => "limit",
        AttemptOutcome::Error => "error",
        AttemptOutcome::Invalid => "invalid",
        AttemptOutcome::Skipped => "skipped",
        AttemptOutcome::Busy => "busy",
        AttemptOutcome::Fenced => "fenced",
        _ => return None,
    };
    Some(json!({"provider": a.provider, "outcome": outcome, "ms": a.ms}))
}

/// A JSON body with an explicit content type.
pub(super) fn json(status: StatusCode, content_type: &'static str, body: &Value) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, content_type)],
        body.to_string(),
    )
        .into_response()
}
