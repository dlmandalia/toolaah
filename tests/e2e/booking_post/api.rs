//! booking_post clients: the UI routes (`08-delta-v042-api.md` §2, `X-Source:
//! ui`, no token, FR-1), the bridge->core routes (§1, `X-Source: wa` +
//! bridge bearer, so a test can act as the bridge while the real one is
//! stopped), the S111 confirm, and the stub send log with `path`/`fields`.
//!
//! Contract assumptions, kept in this file only (U2.46 `paths/booking_
//! post.yaml` is not on main; where it lands with other names, follow it):
//! - confirm = M09 save `POST /v1/trades` with the S111 terms (txn §2 "intent
//!   on confirm"); the booking_post id is read from the reply
//!   (`booking_post_id` or `booking_post.id`) or, failing that, from the DB;
//! - pull items of this kind carry `kind: "booking_post"`, `id` (outbox id),
//!   and `lease_remaining_ms` (api §1, R2-4);
//! - errors are problem+json with `code_num` (core-v1.yaml `Problem`);
//! - the bridge bearer is the test secret `tests/.secrets/core_token`
//!   (03-hld-test.md §2; core-v1.yaml `bridgeBearer`);
//! - UI writes carry `If-Match: <version>` and `expected_version` (api head).

use std::fs;
use std::net::SocketAddr;
use std::time::Duration;

use crate::outbound::api::{ACTOR, E2eError, R, SILVER_ID, fail, list, random_u64};
use crate::outbound::http::{self, Response};
use crate::outbound::json::{Map, Value};

/// An object from `(key, value)` pairs (`json!` is not in textual scope
/// here: `booking_post` is registered before `outbound`).
pub fn obj(pairs: Vec<(&str, Value)>) -> Value {
    Value::Object(
        pairs
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect::<Map>(),
    )
}

pub fn int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// A fresh Idempotency-Key.
pub fn new_key(tag: &str) -> String {
    format!("ho-{tag}-{:016x}", random_u64())
}

/// Status, problem `code_num` and JSON body of one reply.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub code: Option<i64>,
    pub body: Value,
}

impl Reply {
    pub fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// 503 with 3001 / 3004 / 3006: the caller retries with the same key.
    pub fn is_retryable(&self) -> bool {
        self.status == 503 && matches!(self.code, Some(3001 | 3004 | 3006))
    }

    pub fn ok(self, what: &str) -> R<Value> {
        if self.is_ok() {
            Ok(self.body)
        } else {
            fail(format!(
                "{what} -> {} {:?}: {}",
                self.status, self.code, self.body
            ))
        }
    }

    pub fn expect(&self, status: u16, code: i64, what: &str) -> R<()> {
        if self.status == status && self.code == Some(code) {
            Ok(())
        } else {
            fail(format!(
                "{what}: expected {status} / {code}, got {} {:?}: {}",
                self.status, self.code, self.body
            ))
        }
    }
}

pub fn parse_reply(resp: &Response) -> Reply {
    let body = if resp.body.is_empty() {
        Value::Null
    } else {
        resp.json()
            .unwrap_or_else(|_| Value::String(resp.text().chars().take(400).collect()))
    };
    let code = body.get("code_num").and_then(int);
    Reply {
        status: resp.status,
        code,
        body,
    }
}

// ---------------------------------------------------------------- bodies

/// `/ack` body (api §1): `{gowa_msg_id, sent_at, t0, t1, t7, lease_token?}`.
pub fn ack_body(gowa_msg_id: &str, sent_at: &str, t0: &str, t1: &str, t7: &str) -> Value {
    obj(vec![
        ("gowa_msg_id", gowa_msg_id.into()),
        ("sent_at", sent_at.into()),
        ("t0", t0.into()),
        ("t1", t1.into()),
        ("t7", t7.into()),
    ])
}

/// `/fail` body (api §1): `{reason, class, definitive, attempt_no}`.
pub fn fail_body(reason: &str, class: &str, definitive: bool, attempt_no: i64) -> Value {
    obj(vec![
        ("reason", reason.into()),
        ("class", class.into()),
        ("definitive", definitive.into()),
        ("attempt_no", attempt_no.into()),
    ])
}

/// `/unknown` body (api §1): `{reason, phase: 'ATTEMPTING', attempt_no}`.
pub fn unknown_body(reason: &str, attempt_no: i64) -> Value {
    obj(vec![
        ("reason", reason.into()),
        ("phase", "ATTEMPTING".into()),
        ("attempt_no", attempt_no.into()),
    ])
}

pub fn resend_body(expected_version: i64) -> Value {
    obj(vec![("expected_version", expected_version.into())])
}

/// `mark-sent` body; `seen: None` leaves `seen_in_group` out.
pub fn mark_sent_body(expected_version: i64, seen: Option<bool>, note: Option<&str>) -> Value {
    let mut pairs = vec![("expected_version", expected_version.into())];
    if let Some(s) = seen {
        pairs.push(("seen_in_group", s.into()));
    }
    if let Some(n) = note {
        pairs.push(("note", n.into()));
    }
    obj(pairs)
}

pub fn drop_body(expected_version: i64, reason: &str) -> Value {
    obj(vec![
        ("expected_version", expected_version.into()),
        ("reason", reason.into()),
    ])
}

/// S111 terms (955 kg silver, MCX ₹1,53,752/kg, premium -₹300/kg, buy),
/// the same terms as `outbound::api::Core::complete_trade`.
pub fn s111_body(party: i64) -> Value {
    obj(vec![
        ("side", "buy".into()),
        ("pricing_type", "FIXED_MCX".into()),
        ("trade_type", "standard".into()),
        ("counterparty_id", party.into()),
        ("commodity_id", SILVER_ID.into()),
        (
            "qty",
            obj(vec![
                ("value", "9550000".into()),
                ("unit_code", "kg".into()),
            ]),
        ),
        ("mcx_paise", "15375200".into()),
        ("premium_paise", "-30000".into()),
        ("promised_date", "2027-03-31".into()),
    ])
}

// ---------------------------------------------------------------- parsers

/// `booking_post_id` (or `booking_post.id`) in a confirm reply.
pub fn booking_post_id_of(v: &Value) -> Option<i64> {
    v.get("booking_post_id").and_then(int).or_else(|| {
        v.get("booking_post")
            .and_then(|b| b.get("id"))
            .and_then(int)
    })
}

/// One row of `GET /v1/booking-posts/held`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRow {
    pub id: i64,
    pub state: String,
    pub age_s: Option<i64>,
    pub auto_attempts: i64,
    pub manual_resends: i64,
    pub last_reason: Option<String>,
    pub actions: Vec<String>,
}

pub fn parse_held_rows(v: &Value) -> R<Vec<HeldRow>> {
    list(v)?
        .iter()
        .map(|r| {
            let need = |k: &str| {
                r.get(k)
                    .and_then(int)
                    .ok_or_else(|| E2eError(format!("held row without {k}: {r}")))
            };
            let actions = match r.get("actions") {
                Some(Value::Array(a)) => a
                    .iter()
                    .map(|x| {
                        x.as_str()
                            .map(str::to_string)
                            .ok_or_else(|| E2eError(format!("non-string action in {r}")))
                    })
                    .collect::<R<Vec<_>>>()?,
                _ => return fail(format!("held row without actions[]: {r}")),
            };
            Ok(HeldRow {
                id: need("id")?,
                state: r
                    .get("state")
                    .and_then(Value::as_str)
                    .ok_or_else(|| E2eError(format!("held row without state: {r}")))?
                    .to_string(),
                age_s: r.get("age_s").and_then(int),
                auto_attempts: need("auto_attempts")?,
                manual_resends: need("manual_resends")?,
                last_reason: r
                    .get("last_reason")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                actions,
            })
        })
        .collect()
}

/// `GET /v1/booking-posts/alerts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alerts {
    pub held: i64,
    pub send_unknown: i64,
    pub unhanded_60s: i64,
}

pub fn parse_alerts(v: &Value) -> R<Alerts> {
    let need = |k: &str| {
        v.get(k)
            .and_then(int)
            .ok_or_else(|| E2eError(format!("alerts reply without {k}: {v}")))
    };
    Ok(Alerts {
        held: need("held")?,
        send_unknown: need("send_unknown")?,
        unhanded_60s: need("unhanded_60s")?,
    })
}

/// One item of the bridge pull `GET /v1/wa/outbox`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullItem {
    pub id: i64,
    pub kind: String,
    pub booking_post_id: Option<i64>,
    pub lease_remaining_ms: Option<i64>,
}

pub fn parse_pull(v: &Value) -> R<Vec<PullItem>> {
    list(v)?
        .iter()
        .map(|it| {
            Ok(PullItem {
                id: it
                    .get("id")
                    .and_then(int)
                    .ok_or_else(|| E2eError(format!("pull item without id: {it}")))?,
                kind: it
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                booking_post_id: it.get("booking_post_id").and_then(int),
                lease_remaining_ms: it.get("lease_remaining_ms").and_then(int),
            })
        })
        .collect()
}

/// `/ack` 200 body `{booking_post_id, state, posted}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AckResult {
    pub booking_post_id: Option<i64>,
    pub state: Option<String>,
    pub posted: bool,
}

pub fn parse_ack(v: &Value) -> R<AckResult> {
    let posted = match v.get("posted") {
        Some(Value::Bool(b)) => *b,
        _ => return fail(format!("/ack reply without boolean posted: {v}")),
    };
    Ok(AckResult {
        booking_post_id: v.get("booking_post_id").and_then(int),
        state: v.get("state").and_then(Value::as_str).map(str::to_string),
        posted,
    })
}

/// One record of the stub's `GET /test/sends`:
/// `{seq, kind, path, fields, message_id, received_at}`.
#[derive(Debug, Clone, PartialEq)]
pub struct StubRecord {
    pub seq: i64,
    pub kind: String,
    pub path: String,
    pub phone: String,
    pub message_id: String,
    pub fields: Value,
}

impl StubRecord {
    /// Some string field of the record equals `s` (e.g. the emoji).
    pub fn has_field_value(&self, s: &str) -> bool {
        match &self.fields {
            Value::Object(o) => o.values().any(|v| v.as_str() == Some(s)),
            _ => false,
        }
    }
}

pub fn parse_stub_records(v: &Value) -> R<Vec<StubRecord>> {
    list(v)?
        .iter()
        .map(|rec| {
            let fields = rec.get("fields").cloned().unwrap_or(Value::Null);
            let s = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").to_string();
            Ok(StubRecord {
                seq: rec
                    .get("seq")
                    .and_then(int)
                    .ok_or_else(|| E2eError(format!("stub record without seq: {rec}")))?,
                kind: s(rec.get("kind")),
                path: s(rec.get("path")),
                phone: s(fields.get("phone")),
                message_id: s(rec.get("message_id")),
                fields,
            })
        })
        .collect()
}

// ---------------------------------------------------------------- clients

fn send(
    addr: SocketAddr,
    timeout: Duration,
    method: &str,
    path: &str,
    headers: &[(&str, String)],
    body: Option<&Value>,
) -> R<Reply> {
    let resp = http::request(addr, method, path, headers, body, timeout)
        .map_err(|e| E2eError(format!("{method} {path}: {e}")))?;
    Ok(parse_reply(&resp))
}

/// UI client (`X-Source: ui`, no token, FR-1).
#[derive(Debug, Clone, Copy)]
pub struct Ui {
    pub addr: SocketAddr,
    pub timeout: Duration,
}

impl Ui {
    pub fn with_timeout(self, timeout: Duration) -> Self {
        Self { timeout, ..self }
    }

    fn call(
        &self,
        method: &str,
        path: &str,
        key: Option<&str>,
        if_match: Option<i64>,
        body: Option<&Value>,
    ) -> R<Reply> {
        let mut h = vec![
            ("X-Source", "ui".to_string()),
            ("X-Actor", ACTOR.to_string()),
        ];
        if let Some(k) = key {
            h.push(("Idempotency-Key", k.to_string()));
        }
        if let Some(v) = if_match {
            h.push(("If-Match", v.to_string()));
        }
        send(self.addr, self.timeout, method, path, &h, body)
    }

    /// The confirm (M09 save) of an S111 booking for `party` under `key`.
    pub fn confirm_s111(&self, party: i64, key: &str) -> R<Reply> {
        self.call(
            "POST",
            "/v1/trades",
            Some(key),
            None,
            Some(&s111_body(party)),
        )
    }

    pub fn held(&self, state: &str) -> R<Vec<HeldRow>> {
        let v = self
            .call(
                "GET",
                &format!("/v1/booking-posts/held?state={state}"),
                None,
                None,
                None,
            )?
            .ok("GET /v1/booking-posts/held")?;
        parse_held_rows(&v)
    }

    pub fn held_row(&self, state: &str, id: i64) -> R<Option<HeldRow>> {
        Ok(self.held(state)?.into_iter().find(|r| r.id == id))
    }

    pub fn alerts(&self) -> R<Alerts> {
        let v = self
            .call("GET", "/v1/booking-posts/alerts", None, None, None)?
            .ok("GET /v1/booking-posts/alerts")?;
        parse_alerts(&v)
    }

    pub fn resend(&self, id: i64, version: i64, key: &str) -> R<Reply> {
        self.call(
            "POST",
            &format!("/v1/booking-posts/{id}/resend"),
            Some(key),
            Some(version),
            Some(&resend_body(version)),
        )
    }

    pub fn mark_sent(&self, id: i64, version: i64, seen: Option<bool>, key: &str) -> R<Reply> {
        self.call(
            "POST",
            &format!("/v1/booking-posts/{id}/mark-sent"),
            Some(key),
            Some(version),
            Some(&mark_sent_body(
                version,
                seen,
                Some("seen in LKS group (holdout)"),
            )),
        )
    }

    pub fn drop_post(&self, id: i64, version: i64, key: &str) -> R<Reply> {
        self.call(
            "POST",
            &format!("/v1/booking-posts/{id}/drop"),
            Some(key),
            Some(version),
            Some(&drop_body(version, "holdout drop")),
        )
    }

    /// Raw LKS allowlist JIDs (`/v1/settings/lks-allowlist`), unmodified.
    pub fn lks_jids(&self) -> R<Vec<String>> {
        let v = self
            .call("GET", "/v1/settings/lks-allowlist", None, None, None)?
            .ok("GET /v1/settings/lks-allowlist")?;
        let arr = match v.get("value").unwrap_or(&v) {
            Value::Array(a) => a.clone(),
            Value::Object(o) => match o.get("jids").or_else(|| o.get("items")) {
                Some(Value::Array(a)) => a.clone(),
                _ => return fail(format!("lks-allowlist without a JID list: {v}")),
            },
            _ => return fail(format!("lks-allowlist without a JID list: {v}")),
        };
        Ok(arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect())
    }
}

/// Test secret the bridge presents (`tests/.secrets/core_token`).
pub fn bridge_token() -> R<String> {
    let path = super::ops::repo_root()
        .join("tests")
        .join(".secrets")
        .join("core_token");
    let t = fs::read_to_string(&path)
        .map_err(|e| E2eError(format!("bridge token {}: {e}", path.display())))?;
    let t = t.trim().to_string();
    if t.is_empty() {
        return fail(format!("bridge token {} is empty", path.display()));
    }
    Ok(t)
}

/// The test acting as `toolaah-wa-bridge` (api §1; real bridge stopped).
#[derive(Debug, Clone)]
pub struct Bridge {
    pub addr: SocketAddr,
    pub timeout: Duration,
    pub token: String,
}

impl Bridge {
    fn headers(&self, key: Option<&str>) -> Vec<(&'static str, String)> {
        let mut h = vec![
            ("X-Source", "wa".to_string()),
            ("Authorization", format!("Bearer {}", self.token)),
        ];
        if let Some(k) = key {
            h.push(("Idempotency-Key", k.to_string()));
        }
        h
    }

    /// One long-poll page (claims what it returns).
    pub fn pull(&self, wait_ms: u64) -> R<Vec<PullItem>> {
        let path = format!("/v1/wa/outbox?wait_ms={wait_ms}");
        let timeout = self.timeout + Duration::from_millis(wait_ms);
        let v = send(self.addr, timeout, "GET", &path, &self.headers(None), None)?
            .ok("GET /v1/wa/outbox")?;
        parse_pull(&v)
    }

    pub fn ack(&self, outbox: i64, key: &str, body: &Value) -> R<Reply> {
        let path = format!("/v1/wa/outbox/{outbox}/ack");
        send(
            self.addr,
            self.timeout,
            "POST",
            &path,
            &self.headers(Some(key)),
            Some(body),
        )
    }

    pub fn fail_send(&self, outbox: i64, key: &str, body: &Value) -> R<Reply> {
        let path = format!("/v1/wa/outbox/{outbox}/fail");
        send(
            self.addr,
            self.timeout,
            "POST",
            &path,
            &self.headers(Some(key)),
            Some(body),
        )
    }

    pub fn unknown(&self, outbox: i64, key: &str, body: &Value) -> R<Reply> {
        let path = format!("/v1/wa/outbox/{outbox}/unknown");
        send(
            self.addr,
            self.timeout,
            "POST",
            &path,
            &self.headers(Some(key)),
            Some(body),
        )
    }
}

/// The fake WA bridge's send log with paths and fields.
#[derive(Debug, Clone, Copy)]
pub struct StubLog {
    pub addr: SocketAddr,
    pub timeout: Duration,
}

impl StubLog {
    pub fn records(&self) -> R<Vec<StubRecord>> {
        let r = send(self.addr, self.timeout, "GET", "/test/sends", &[], None)?;
        if r.status != 200 {
            return fail(format!("stub GET /test/sends -> {}", r.status));
        }
        parse_stub_records(&r.body)
    }

    pub fn max_seq(&self) -> R<i64> {
        Ok(self.records()?.iter().map(|r| r.seq).max().unwrap_or(0))
    }
}
