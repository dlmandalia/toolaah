//! Clients for the three stack surfaces the outbound suite drives: core
//! (`/v1`, `X-Source: ui`, no token, FR-1), the fake WA bridge send log
//! (`toolaah-gowa-stub`, `GET /test/sends`) and the fake clock
//! (`POST /v1/test/clock` on core and bridge, 03-hld-test.md §4).
//!
//! Routes and bodies follow `04-lld/06-delta-v032-data.md` §4 and
//! `contracts/openapi/core-v1.yaml`. Where the LLD names a route but no
//! OpenAPI path file is published yet (U2.39 `paths/outbound.yaml`,
//! `paths/contacts.yaml`), the shape used is written next to the call, so
//! this file is the one place to adjust when the published contract lands.

use std::collections::hash_map::RandomState;
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::http::{self, Response};

/// Every failure of the suite: a message with enough context to act on.
#[derive(Clone, PartialEq, Eq)]
pub struct E2eError(pub String);

impl fmt::Debug for E2eError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for E2eError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for E2eError {}

pub type R<T> = Result<T, E2eError>;

pub fn fail<T>(msg: impl Into<String>) -> R<T> {
    Err(E2eError(msg.into()))
}

/// A random u64 without reading any clock (process-random hasher keys).
pub fn random_u64() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut h = RandomState::new().build_hasher();
    h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    h.write_u32(std::process::id());
    h.finish()
}

/// A fresh Indian mobile number in E.164 (`+91` + 10 digits, first 9).
pub fn fresh_number() -> String {
    format!("+919{:09}", random_u64() % 1_000_000_000)
}

/// Digits of a phone or WA JID: `+91 98...` and `9198...@s.whatsapp.net`
/// both reduce to `9198...`.
pub fn digits(phone_or_jid: &str) -> String {
    let local = phone_or_jid.split('@').next().unwrap_or("");
    let local = local.split(':').next().unwrap_or("");
    local.chars().filter(char::is_ascii_digit).collect()
}

/// Party role (`contracts/openapi/paths/parties.yaml` roles enum).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Client,
    Supplier,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Client => "client",
            Self::Supplier => "supplier",
        }
    }
}

/// FR-133 global gate state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Open,
    Closed,
}

/// One row of `GET /v1/outbox/held` (`HELD_GATED` or `HELD_EXPIRED`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub id: i64,
    pub state: String,
    pub party_id: Option<i64>,
}

/// One record of the stub's `GET /test/sends`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Send {
    pub seq: i64,
    pub kind: String,
    pub phone: String,
    pub message: Option<String>,
    pub message_id: String,
}

/// One saved contact of `GET /v1/parties/{id}/contacts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub number: String,
    pub source_msg_id: Option<String>,
}

fn int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// The list in a reply: a top-level array, or the `items` array of a page.
pub fn list(v: &Value) -> R<&Vec<Value>> {
    match v {
        Value::Array(a) => Ok(a),
        Value::Object(o) => match o.get("items") {
            Some(Value::Array(a)) => Ok(a),
            _ => fail(format!("expected a list or {{items:[...]}}, got {v}")),
        },
        _ => fail(format!("expected a list or {{items:[...]}}, got {v}")),
    }
}

pub fn parse_held(v: &Value) -> R<Vec<Held>> {
    list(v)?
        .iter()
        .map(|row| {
            let id = row
                .get("id")
                .and_then(int)
                .ok_or_else(|| E2eError(format!("held row without id: {row}")))?;
            let state = row
                .get("state")
                .and_then(Value::as_str)
                .ok_or_else(|| E2eError(format!("held row without state: {row}")))?
                .to_string();
            let party_id = row.get("party_id").and_then(int);
            Ok(Held {
                id,
                state,
                party_id,
            })
        })
        .collect()
}

pub fn parse_sends(v: &Value) -> R<Vec<Send>> {
    list(v)?
        .iter()
        .map(|rec| {
            let fields = rec.get("fields").cloned().unwrap_or(Value::Null);
            Ok(Send {
                seq: rec.get("seq").and_then(int).unwrap_or(0),
                kind: rec
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                phone: fields
                    .get("phone")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                message: fields
                    .get("message")
                    .or_else(|| fields.get("caption"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                message_id: rec
                    .get("message_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            })
        })
        .collect()
}

/// `true` for an event that records the FR-135 expiry of an outbox row.
pub fn is_expiry_event(ev: &Value) -> bool {
    ev.get("action")
        .and_then(Value::as_str)
        .is_some_and(|a| a.to_ascii_lowercase().contains("expir"))
}

/// Core API client (UI source, no token: FR-1).
#[derive(Debug, Clone, Copy)]
pub struct Core {
    pub addr: SocketAddr,
    pub timeout: Duration,
}

/// Actor on every UI write (V15: the authenticated UI sender).
pub const ACTOR: &str = "holdout-e2e";
/// Seeded legal entity the stack provides for new parties (PartyCreate
/// requires `legal_entity_id`; no create route exists).
pub const LEGAL_ENTITY_ID: i64 = 1;
/// `commodity.id` of silver (first row of `0001_unit_commodity.sql`).
pub const SILVER_ID: i64 = 1;

impl Core {
    fn call(
        &self,
        method: &str,
        path: &str,
        if_match: Option<String>,
        body: Option<&Value>,
    ) -> R<Response> {
        let mut headers = vec![("X-Source", "ui".to_string()), ("X-Actor", ACTOR.to_string())];
        if method != "GET" {
            headers.push(("Idempotency-Key", format!("ho-{:016x}", random_u64())));
        }
        if let Some(v) = if_match {
            headers.push(("If-Match", v));
        }
        http::request(self.addr, method, path, &headers, body, self.timeout)
            .map_err(|e| E2eError(format!("core {method} {path}: {e}")))
    }

    /// A 2xx JSON reply or an error naming the call.
    fn ok(
        &self,
        method: &str,
        path: &str,
        if_match: Option<String>,
        body: Option<&Value>,
    ) -> R<Value> {
        let resp = self.call(method, path, if_match, body)?;
        if !resp.is_success() {
            return fail(format!(
                "core {method} {path} -> {}: {}",
                resp.status,
                resp.text().chars().take(400).collect::<String>()
            ));
        }
        if resp.body.is_empty() {
            return Ok(Value::Null);
        }
        resp.json()
            .map_err(|e| E2eError(format!("core {method} {path}: reply not JSON: {e}")))
    }

    pub fn create_party(&self, role: Role) -> R<i64> {
        let tag = format!("{:08X}", random_u64() as u32);
        let body = json!({
            "code": format!("HO{tag}"),
            "display_name": format!("HOLDOUT {tag}"),
            "legal_entity_id": LEGAL_ENTITY_ID,
            "tds_rate_bp": 10,
            "roles": [role.as_str()],
        });
        let v = self.ok("POST", "/v1/parties", None, Some(&body))?;
        v.get("id")
            .and_then(int)
            .ok_or_else(|| E2eError(format!("createParty reply without id: {v}")))
    }

    /// FR-74 contact row: `POST /v1/parties/{id}/contacts`
    /// `{number, nickname, source_msg_id}` (06-delta data §3-4).
    pub fn add_contact(&self, party: i64, number: &str, source_msg_id: &str) -> R<()> {
        let body = json!({
            "number": number,
            "nickname": format!("HOLDOUT {party}"),
            "source_msg_id": source_msg_id,
        });
        self.ok(
            "POST",
            &format!("/v1/parties/{party}/contacts"),
            None,
            Some(&body),
        )
        .map(|_| ())
    }

    pub fn contacts(&self, party: i64) -> R<Vec<Contact>> {
        let v = self.ok("GET", &format!("/v1/parties/{party}/contacts"), None, None)?;
        Ok(list(&v)?
            .iter()
            .map(|c| Contact {
                number: c
                    .get("number")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                source_msg_id: c
                    .get("source_msg_id")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            })
            .collect())
    }

    /// FR-132: `PATCH /v1/parties/{id}/send-switch {on}`. A new party's
    /// `party_send_switch.version` is 1 (0202 default); every flip bumps it.
    pub fn set_switch(&self, party: i64, on: bool, version: i64) -> R<()> {
        self.ok(
            "PATCH",
            &format!("/v1/parties/{party}/send-switch"),
            Some(version.to_string()),
            Some(&json!({ "on": on })),
        )
        .map(|_| ())
    }

    /// `GET /v1/settings/outbound-gate` -> `(state, gate_version)`.
    pub fn gate(&self) -> R<(Gate, i64)> {
        let v = self.ok("GET", "/v1/settings/outbound-gate", None, None)?;
        let state = match v.get("state").and_then(Value::as_str) {
            Some("OPEN") => Gate::Open,
            Some("CLOSED") => Gate::Closed,
            _ => return fail(format!("outbound-gate reply without OPEN|CLOSED state: {v}")),
        };
        let version = v
            .get("gate_version")
            .and_then(int)
            .ok_or_else(|| E2eError(format!("outbound-gate reply without gate_version: {v}")))?;
        Ok((state, version))
    }

    /// Puts the FR-133 gate in `want`. Open carries the confirm step and
    /// Dipen's approval text (FR-133, 06-delta data §4).
    pub fn ensure_gate(&self, want: Gate) -> R<()> {
        let (state, version) = self.gate()?;
        if state == want {
            return Ok(());
        }
        match want {
            Gate::Open => self.ok(
                "POST",
                "/v1/settings/outbound-gate/open",
                Some(version.to_string()),
                Some(&json!({
                    "confirm": true,
                    "approval_text": "Dipen: demo approved, open the party send gate",
                })),
            )?,
            Gate::Closed => self.ok(
                "POST",
                "/v1/settings/outbound-gate/close",
                Some(version.to_string()),
                Some(&json!({})),
            )?,
        };
        let (now, _) = self.gate()?;
        if now != want {
            return fail(format!("outbound gate is {now:?} after asking for {want:?}"));
        }
        Ok(())
    }

    /// `GET /v1/settings/{key}` -> `(version, value)`.
    pub fn setting(&self, key: &str) -> R<(i64, Value)> {
        let v = self.ok("GET", &format!("/v1/settings/{key}"), None, None)?;
        let version = v
            .get("version")
            .and_then(int)
            .ok_or_else(|| E2eError(format!("setting {key} without version: {v}")))?;
        Ok((version, v.get("value").cloned().unwrap_or(Value::Null)))
    }

    /// Sets `outbox.trading_day_end` (FR-135, `HH:MM` IST) if it differs.
    pub fn ensure_trading_day_end(&self, hhmm: &str) -> R<()> {
        let key = "outbox.trading_day_end";
        let (version, value) = self.setting(key)?;
        if value.as_str() == Some(hhmm) {
            return Ok(());
        }
        self.ok(
            "PATCH",
            &format!("/v1/settings/{key}"),
            Some(version.to_string()),
            Some(&json!({ "value": hhmm })),
        )?;
        let (_, now) = self.setting(key)?;
        if now.as_str() != Some(hhmm) {
            return fail(format!("{key} is {now} after setting {hhmm}"));
        }
        Ok(())
    }

    /// LKS group JIDs (`/v1/settings/lks-allowlist`), as digits.
    pub fn lks_allowlist(&self) -> R<Vec<String>> {
        let v = self.ok("GET", "/v1/settings/lks-allowlist", None, None)?;
        let arr = match v.get("value").unwrap_or(&v) {
            Value::Array(a) => a.clone(),
            Value::Object(o) => match o.get("jids").or_else(|| o.get("items")) {
                Some(Value::Array(a)) => a.clone(),
                _ => return fail(format!("lks-allowlist reply without a JID list: {v}")),
            },
            _ => return fail(format!("lks-allowlist reply without a JID list: {v}")),
        };
        Ok(arr
            .iter()
            .filter_map(Value::as_str)
            .map(digits)
            .filter(|d| !d.is_empty())
            .collect())
    }

    /// A complete silver trade on serial 111 terms (S111: 955 kg, MCX
    /// ₹1,53,752/kg, premium -₹300/kg): both MCX and premium booked, so it
    /// is complete (FR-7, FR-68, FR-141). Returns the trade id.
    pub fn complete_trade(&self, party: i64) -> R<i64> {
        let body = json!({
            "side": "buy",
            "pricing_type": "FIXED_MCX",
            "trade_type": "standard",
            "counterparty_id": party,
            "commodity_id": SILVER_ID,
            "qty": { "value": "9550000", "unit_code": "kg" },
            "mcx_paise": "15375200",
            "premium_paise": "-30000",
            "promised_date": "2027-03-31",
        });
        let v = self.ok("POST", "/v1/trades", None, Some(&body))?;
        v.get("id")
            .and_then(int)
            .ok_or_else(|| E2eError(format!("createTrade reply without id: {v}")))
    }

    pub fn held(&self) -> R<Vec<Held>> {
        let v = self.ok("GET", "/v1/outbox/held", None, None)?;
        parse_held(&v)
    }

    pub fn held_for(&self, party: i64) -> R<Vec<Held>> {
        Ok(self
            .held()?
            .into_iter()
            .filter(|h| h.party_id == Some(party))
            .collect())
    }

    /// Every FR-2 event on one outbox row (`GET /v1/events`, paged).
    pub fn outbox_events(&self, outbox_id: i64) -> R<Vec<Value>> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..50 {
            let mut path = format!("/v1/events?object_type=outbox&object_id={outbox_id}&limit=200");
            if let Some(c) = &cursor {
                path += &format!("&cursor={c}");
            }
            let v = self.ok("GET", &path, None, None)?;
            out.extend(list(&v)?.iter().cloned());
            match v.get("next_cursor").and_then(Value::as_str) {
                Some(c) if !c.is_empty() && cursor.as_deref() != Some(c) => {
                    cursor = Some(c.to_string());
                }
                _ => return Ok(out),
            }
        }
        Ok(out)
    }
}

/// The fake WA bridge (`toolaah-gowa-stub`, test control routes).
#[derive(Debug, Clone, Copy)]
pub struct Stub {
    pub addr: SocketAddr,
    pub timeout: Duration,
}

impl Stub {
    pub fn sends(&self) -> R<Vec<Send>> {
        let resp = http::request(self.addr, "GET", "/test/sends", &[], None, self.timeout)
            .map_err(|e| E2eError(format!("stub GET /test/sends: {e}")))?;
        if resp.status != 200 {
            return fail(format!("stub GET /test/sends -> {}", resp.status));
        }
        let v = resp
            .json()
            .map_err(|e| E2eError(format!("stub /test/sends not JSON: {e}")))?;
        parse_sends(&v)
    }

    /// Sends whose destination is one of `numbers` (compared as digits).
    pub fn sends_to(&self, numbers: &[String]) -> R<Vec<Send>> {
        let want: Vec<String> = numbers.iter().map(|n| digits(n)).collect();
        Ok(self
            .sends()?
            .into_iter()
            .filter(|s| want.contains(&digits(&s.phone)))
            .collect())
    }

    /// Posts one inbound GOWA message through the stub to the bridge, in
    /// the shape of the stub's shipped `inbound_text` fixture. A reply
    /// names the message it quotes in `payload.replied_to_id` (the GOWA
    /// reply field the bridge maps to `reply_to_msg_id`).
    pub fn inbound(
        &self,
        msg_id: &str,
        chat_jid: &str,
        from_jid: &str,
        body: &str,
        reply_to: Option<&str>,
    ) -> R<()> {
        let mut payload = json!({
            "id": msg_id,
            "chat_id": chat_jid,
            "from": from_jid,
            "from_name": "LKS Clerk",
            "timestamp": "2026-11-30T05:00:00Z",
            "is_from_me": false,
            "body": body,
        });
        if let (Some(r), Some(o)) = (reply_to, payload.as_object_mut()) {
            o.insert("replied_to_id".into(), json!(r));
        }
        let wrapped = json!({ "payload": {
            "event": "message",
            "device_id": "628000000000@s.whatsapp.net",
            "payload": payload,
        }});
        let resp = http::request(
            self.addr,
            "POST",
            "/test/webhook",
            &[],
            Some(&wrapped),
            self.timeout,
        )
        .map_err(|e| E2eError(format!("stub POST /test/webhook: {e}")))?;
        if resp.status != 200 {
            return fail(format!(
                "stub POST /test/webhook -> {}: {}",
                resp.status,
                resp.text()
            ));
        }
        let v = resp
            .json()
            .map_err(|e| E2eError(format!("stub /test/webhook not JSON: {e}")))?;
        match v.get("bridge_status").and_then(Value::as_u64) {
            Some(s) if (200..300).contains(&s) => Ok(()),
            other => fail(format!("bridge answered the inbound webhook with {other:?}")),
        }
    }
}

/// Fake clock on core and bridge, moved together.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    pub core: SocketAddr,
    pub bridge: SocketAddr,
    pub timeout: Duration,
}

pub const CLOCK_PATH: &str = "/v1/test/clock";

impl Clock {
    /// Wall clock to `rfc3339` (UTC) on both.
    pub fn set(&self, rfc3339: &str) -> R<()> {
        self.both(&json!({ "set": rfc3339 }))
    }

    /// Wall and monotonic time forward by `ms` on both; wakes due sleepers.
    pub fn advance_ms(&self, ms: u64) -> R<()> {
        self.both(&json!({ "advance_ms": ms }))
    }

    fn both(&self, body: &Value) -> R<()> {
        for (name, addr) in [("toolaah-core", self.core), ("toolaah-wa-bridge", self.bridge)] {
            let resp = http::request(addr, "POST", CLOCK_PATH, &[], Some(body), self.timeout)
                .map_err(|e| E2eError(format!("{name} {CLOCK_PATH}: {e}")))?;
            if !resp.is_success() {
                return fail(format!(
                    "{name} {CLOCK_PATH} {body} -> {}: {}",
                    resp.status,
                    resp.text()
                ));
            }
        }
        Ok(())
    }
}

/// IST wall time `YYYY-MM-DD hh:mm:ss` as RFC 3339 UTC (IST = UTC+05:30,
/// no DST). Only whole days of one month are needed here.
pub fn ist_to_utc(year: u32, month: u32, day: u32, h: u32, m: u32, s: u32) -> String {
    let ist_secs = i64::from(h) * 3600 + i64::from(m) * 60 + i64::from(s);
    let mut utc = ist_secs - (5 * 3600 + 30 * 60);
    let (mut y, mut mo, mut d) = (year, month, day);
    if utc < 0 {
        utc += 86_400;
        if d > 1 {
            d -= 1;
        } else {
            if mo > 1 {
                mo -= 1;
            } else {
                mo = 12;
                y -= 1;
            }
            d = days_in(y, mo);
        }
    }
    format!(
        "{y:04}-{mo:02}-{d:02}T{:02}:{:02}:{:02}Z",
        utc / 3600,
        (utc / 60) % 60,
        utc % 60
    )
}

fn days_in(y: u32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y.is_multiple_of(4) && !y.is_multiple_of(100)) || y.is_multiple_of(400) => 29,
        _ => 28,
    }
}
