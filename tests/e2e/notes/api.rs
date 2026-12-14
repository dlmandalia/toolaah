//! Clients for the three stack surfaces the notes ATs drive: core `/v1`
//! (`contracts/openapi/core-v1.yaml`, `paths/notes.yaml`), the fake WA
//! bridge (`toolaah-gowa-stub`: `/test/webhook`, `/test/sends`,
//! `/test/reset`) and the fake clock (`POST /v1/test/clock` on core and
//! bridge, 03-hld-test.md §4).
//!
//! The trade's peti count and allotted bars are read from
//! `GET /v1/trades/{id}` as the published Trade schema names them
//! (`peti_count`, `allotted_bars`; CR-121). A missing field is an error,
//! never a zero.
//!
//! Before the first core call, [`Ctx::start`] applies `notes/seed.sql`
//! (one legal entity, one issuer) to the stack's primary once per process
//! and reads the legal entity's id back (CR-151, D-631).

use std::collections::hash_map::RandomState;
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use super::fixture::{self, KG, LEGAL_ENTITY_NAME, SILVER_ID};
use super::http::{self, Response};
use super::json::{self, Value, quote};
use crate::booking_post::{db, ops};
use crate::stack::{self, RetryPolicy, SERVICES};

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

/// `Err` with `msg` unless `cond` holds.
pub fn check(cond: bool, msg: impl Into<String>) -> R<()> {
    if cond { Ok(()) } else { fail(msg) }
}

/// A random u64 without reading any clock (process-random hasher keys).
pub fn random_u64() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut h = RandomState::new().build_hasher();
    h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    h.write_u32(std::process::id());
    h.finish()
}

/// A fresh tag for names, serials and message ids.
pub fn tag() -> String {
    format!("{:010X}", random_u64() & 0xFF_FFFF_FFFF)
}

/// The chat part of a phone or JID, for comparing destinations:
/// `+91 98..`, `9198..@s.whatsapp.net` and `9198..` match; a group id keeps
/// its local part (`1203..-..@g.us` -> `1203..-..`).
pub fn chat_key(phone_or_jid: &str) -> String {
    let local = phone_or_jid.split('@').next().unwrap_or("");
    let local = local.split(':').next().unwrap_or("");
    local
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '+')
        .collect::<String>()
        .to_ascii_lowercase()
}

fn service(name: &str) -> R<SocketAddr> {
    SERVICES
        .iter()
        .find(|s| s.name == name)
        .and_then(|s| s.host_addr)
        .ok_or_else(|| E2eError(format!("{name} has no host address in stack::SERVICES")))
}

fn int(v: &Value, key: &str, what: &str) -> R<i64> {
    v.get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| E2eError(format!("{what} without integer `{key}`: {}", short(v))))
}

fn short(v: &Value) -> String {
    format!("{v:?}").chars().take(400).collect()
}

fn text(resp: &Response) -> String {
    resp.body.chars().take(400).collect()
}

/// Polls `f` until it gives `Some`, at most `attempts` x `pause`.
pub fn eventually<T>(what: &str, mut f: impl FnMut() -> R<Option<T>>) -> R<T> {
    let mut last = String::new();
    for _ in 0..POLL_ATTEMPTS {
        match f() {
            Ok(Some(v)) => return Ok(v),
            Ok(None) => {}
            Err(e) => last = e.0,
        }
        thread::sleep(POLL_PAUSE);
    }
    fail(format!(
        "{what}: not seen after {POLL_ATTEMPTS} polls {last}"
    ))
}

/// Gives the stack a settle window: checks `f` holds on every poll.
pub fn steadily(what: &str, mut f: impl FnMut() -> R<()>) -> R<()> {
    for _ in 0..QUIET_POLLS {
        thread::sleep(POLL_PAUSE);
        f().map_err(|e| E2eError(format!("{what}: {e}")))?;
    }
    Ok(())
}

const POLL_ATTEMPTS: u32 = 60;
const QUIET_POLLS: u32 = 8;
const POLL_PAUSE: Duration = Duration::from_millis(250);
const TIMEOUT: Duration = Duration::from_secs(5);

/// Core API client.
#[derive(Debug, Clone, Copy)]
pub struct Core {
    pub addr: SocketAddr,
    /// `legal_entity.id` of the seeded [`LEGAL_ENTITY_NAME`] row, used for
    /// every party the suite creates.
    pub legal_entity_id: i64,
}

/// What `GET /v1/trades/{id}` shows that the ATs read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeView {
    pub reference: String,
    pub version: i64,
    /// `qty.value`, 1e-4 kg.
    pub qty_e4: i64,
    pub reallot_state: String,
    pub raw: Value,
}

impl TradeView {
    /// Silver peti count (`peti_count`, FR-125; Trade schema).
    pub fn peti_count(&self) -> R<i64> {
        int(&self.raw, "peti_count", "trade")
    }

    /// Bars with a live allocation to the trade: the length of
    /// `allotted_bars` (`{bar_id, bar_no, weight}` items; Trade schema,
    /// getTrade only). A missing or non-array field is an error.
    pub fn bar_count(&self) -> R<usize> {
        match self.raw.get("allotted_bars") {
            Some(Value::Array(a)) => Ok(a.len()),
            _ => fail(format!(
                "trade without an `allotted_bars` array: {}",
                short(&self.raw)
            )),
        }
    }
}

/// One sell or buy trade to book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Booking<'a> {
    pub side: &'a str,
    pub party: i64,
    pub qty_e4: i64,
    pub mcx_paise: i64,
    pub premium_paise: i64,
    pub promised_date: &'a str,
}

/// The `POST /v1/parties` body (`PartyCreate`).
pub fn party_body(code: &str, name: &str, role: &str, legal_entity_id: i64) -> String {
    format!(
        r#"{{"code":{},"display_name":{},"legal_entity_id":{legal_entity_id},"tds_rate_bp":10,"roles":[{}]}}"#,
        quote(code),
        quote(name),
        quote(role),
    )
}

/// The `POST /v1/trades` body: a `NORMAL` silver trade with MCX and
/// premium booked (core trade types are `NORMAL` and `INCOMPLETE`).
pub fn trade_body(b: &Booking<'_>) -> String {
    format!(
        r#"{{"side":{},"pricing_type":"FIXED_MCX","trade_type":"NORMAL","counterparty_id":{},"commodity_id":{SILVER_ID},"qty":{{"value":"{}","unit_code":"{KG}"}},"mcx_paise":"{}","premium_paise":"{}","promised_date":{}}}"#,
        quote(b.side),
        b.party,
        b.qty_e4,
        b.mcx_paise,
        b.premium_paise,
        quote(b.promised_date),
    )
}

/// `notes/seed.sql`: the guarded legal entity and issuer inserts.
pub const SEED_SQL: &str = include_str!("seed.sql");

/// `docker compose -f compose.test.yml exec -T toolaah-postgres psql ...
/// -c <SEED_SQL>` with `ON_ERROR_STOP=1`. Building it spawns nothing.
pub fn seed_cmd() -> ops::Cmd {
    db::psql_cmd(SEED_SQL)
}

/// Reads the seeded legal entity's id back by its name.
pub fn seeded_id_cmd() -> ops::Cmd {
    db::psql_cmd(&format!(
        "select id from legal_entity where name = '{LEGAL_ENTITY_NAME}' order by id"
    ))
}

/// The one positive id in `psql -A -t` output, else an error.
pub fn seeded_id(out: &str) -> R<i64> {
    let rows: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    match rows.as_slice() {
        [one] => match one.parse::<i64>() {
            Ok(id) if id > 0 => Ok(id),
            _ => fail(format!(
                "legal_entity {LEGAL_ENTITY_NAME:?}: id {one:?} is not a positive integer"
            )),
        },
        _ => fail(format!(
            "legal_entity {LEGAL_ENTITY_NAME:?}: want exactly one row after the seed, got {}: {out:?}",
            rows.len()
        )),
    }
}

fn run_seed() -> R<i64> {
    let err = |e: crate::outbound::api::E2eError| E2eError(format!("notes seed (CR-151): {}", e.0));
    ops::run(&seed_cmd()).map_err(err)?;
    seeded_id(&ops::run(&seeded_id_cmd()).map_err(err)?)
}

/// Applies `notes/seed.sql` to the stack's primary once per process and
/// returns the seeded legal entity id. A failure is an `Err` for every AT
/// that asks; nothing skips.
pub fn seed() -> R<i64> {
    static SEEDED: OnceLock<R<i64>> = OnceLock::new();
    SEEDED.get_or_init(run_seed).clone()
}

impl Core {
    pub fn call(
        &self,
        method: &str,
        path: &str,
        actor: Option<&str>,
        body: Option<&str>,
    ) -> R<Response> {
        let mut headers = vec![("X-Source", "ui".to_string())];
        if let Some(a) = actor {
            headers.push(("X-Actor", a.to_string()));
        }
        if method != "GET" {
            headers.push(("Idempotency-Key", format!("u322-{}", tag())));
        }
        http::request(self.addr, method, path, &headers, body, TIMEOUT)
            .map_err(|e| E2eError(format!("core {method} {path}: {e}")))
    }

    /// A 2xx JSON reply, or an error naming the call.
    pub fn ok(&self, method: &str, path: &str, body: Option<&str>) -> R<Value> {
        let resp = self.call(method, path, Some(fixture::X_PHONE), body)?;
        if !resp.is_success() {
            return fail(format!(
                "core {method} {path} -> {}: {}",
                resp.status,
                text(&resp)
            ));
        }
        if resp.body.trim().is_empty() {
            return Ok(Value::Null);
        }
        json::parse(&resp.body).map_err(|e| E2eError(format!("core {method} {path}: {e}")))
    }

    /// A string setting (`GET /v1/settings/{key}`, `value` a JSON string).
    pub fn setting_str(&self, key: &str) -> R<String> {
        let v = self.ok("GET", &format!("/v1/settings/{key}"), None)?;
        v.get("value")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| E2eError(format!("setting {key} is not a string: {}", short(&v))))
    }

    pub fn create_party(&self, role: &str) -> R<i64> {
        let t = tag();
        let body = party_body(
            &format!("U322{t}"),
            &format!("U322 NOTES {t}"),
            role,
            self.legal_entity_id,
        );
        let v = self.ok("POST", "/v1/parties", Some(&body))?;
        int(&v, "id", "createParty reply")
    }

    /// `POST /v1/trades`: a silver trade with MCX and premium booked.
    pub fn book(&self, b: &Booking<'_>) -> R<i64> {
        let body = trade_body(b);
        let v = self.ok("POST", "/v1/trades", Some(&body))?;
        int(&v, "id", "createTrade reply")
    }

    pub fn trade(&self, id: i64) -> R<TradeView> {
        let v = self.ok("GET", &format!("/v1/trades/{id}"), None)?;
        let qty_e4 = v
            .get("qty")
            .and_then(|q| q.get("value"))
            .and_then(Value::as_i64)
            .ok_or_else(|| E2eError(format!("trade {id} without qty.value: {}", short(&v))))?;
        Ok(TradeView {
            reference: v
                .get("ref")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            version: int(&v, "version", "trade")?,
            qty_e4,
            reallot_state: v
                .get("reallot_state")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            raw: v,
        })
    }

    /// Waits until the post-COMMIT re-allot of a trade is DONE, so any
    /// normal allot that would run for it has run.
    pub fn reallot_done(&self, id: i64) -> R<TradeView> {
        eventually(&format!("trade {id} reallot_state DONE"), || {
            let t = self.trade(id)?;
            Ok((t.reallot_state == "DONE").then_some(t))
        })
    }

    /// `POST /v1/receipts`: bars of `weights_e4` kg against buy `trade`.
    pub fn receive(&self, trade: i64, weights_e4: &[i64]) -> R<()> {
        let bars: Vec<String> = weights_e4
            .iter()
            .map(|w| {
                format!(
                    r#"{{"bar_no":{},"weight":{{"value":"{w}","unit_code":"{KG}"}},"brand":"U322 REFINER","declared_weight":{{"value":"{w}","unit_code":"{KG}"}}}}"#,
                    quote(&format!("U322-{}", tag())),
                )
            })
            .collect();
        let body = format!(r#"{{"trade_id":{trade},"bars":[{}]}}"#, bars.join(","));
        self.ok("POST", "/v1/receipts", Some(&body)).map(|_| ())
    }

    /// `POST /v1/allotments/run {date, party, peti}`; the raw reply.
    pub fn allot_run(&self, date: &str, party: i64, peti: i64) -> R<Response> {
        let body = format!(
            r#"{{"date":{},"party":{party},"peti":{peti}}}"#,
            quote(date)
        );
        self.call(
            "POST",
            "/v1/allotments/run",
            Some(fixture::X_PHONE),
            Some(&body),
        )
    }

    /// The first active vault (`GET /v1/vaults`).
    pub fn vault(&self) -> R<i64> {
        let v = self.ok("GET", "/v1/vaults", None)?;
        v.items()
            .unwrap_or(&[])
            .iter()
            .find(|row| row.get("active") == Some(&Value::Bool(true)))
            .and_then(|row| row.get("id").and_then(Value::as_i64))
            .ok_or_else(|| E2eError(format!("no active vault: {}", short(&v))))
    }

    /// `POST /v1/dos {trade_ids, vault_id}` (the DO and its pack list); the
    /// raw reply.
    pub fn request_do(&self, trade: i64, vault: i64) -> R<Response> {
        let body = format!(r#"{{"trade_ids":[{trade}],"vault_id":{vault}}}"#);
        self.call("POST", "/v1/dos", Some(fixture::X_PHONE), Some(&body))
    }

    /// `POST /v1/trades/{id}/qty-cut {qty, sqoff_mcx_paise}` with `X-Actor`
    /// (UI cut). Returns the ask's `q_no` from the 202 `{ask}`.
    pub fn qty_cut(&self, trade: i64, qty_e4: i64, sqoff_paise: i64, actor: &str) -> R<String> {
        let path = format!("/v1/trades/{trade}/qty-cut");
        let body = format!(r#"{{"qty":"{qty_e4}","sqoff_mcx_paise":"{sqoff_paise}"}}"#);
        let resp = self.call("POST", &path, Some(actor), Some(&body))?;
        if resp.status != 202 {
            return fail(format!(
                "core POST {path} -> {} (want 202 {{ask}}): {}",
                resp.status,
                text(&resp)
            ));
        }
        let v = json::parse(&resp.body).map_err(|e| E2eError(format!("POST {path}: {e}")))?;
        v.get("ask")
            .and_then(|a| a.get("q_no"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| E2eError(format!("qty-cut reply without ask.q_no: {}", short(&v))))
    }

    /// Settlements of one trade (`GET /v1/settlements`, filtered here).
    pub fn settlements(&self, trade: i64) -> R<Vec<Value>> {
        let v = self.ok("GET", "/v1/settlements", None)?;
        let rows = v
            .items()
            .ok_or_else(|| E2eError(format!("settlements reply is not a list: {}", short(&v))))?;
        Ok(rows
            .iter()
            .filter(|s| s.get("trade_id").and_then(Value::as_i64) == Some(trade))
            .cloned()
            .collect())
    }

    /// Notes of one trade: those whose `settlement_id` is one of its
    /// settlements (`GET /v1/notes`).
    pub fn notes(&self, trade: i64) -> R<Vec<Value>> {
        let ids: Vec<i64> = self
            .settlements(trade)?
            .iter()
            .filter_map(|s| s.get("id").and_then(Value::as_i64))
            .collect();
        let v = self.ok("GET", "/v1/notes", None)?;
        let rows = v
            .items()
            .ok_or_else(|| E2eError(format!("notes reply is not a list: {}", short(&v))))?;
        Ok(rows
            .iter()
            .filter(|n| {
                n.get("settlement_id")
                    .and_then(Value::as_i64)
                    .is_some_and(|s| ids.contains(&s))
            })
            .cloned()
            .collect())
    }

    /// Every event on one trade (`GET /v1/events?object_type=trade`, paged).
    pub fn trade_events(&self, trade: i64) -> R<Vec<Value>> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..50 {
            let mut path = format!("/v1/events?object_type=trade&object_id={trade}&limit=200");
            if let Some(c) = &cursor {
                path += &format!("&cursor={c}");
            }
            let v = self.ok("GET", &path, None)?;
            out.extend(v.items().unwrap_or(&[]).iter().cloned());
            match v.get("next_cursor").and_then(Value::as_str) {
                Some(c) if !c.is_empty() && cursor.as_deref() != Some(c) => {
                    cursor = Some(c.to_string());
                }
                _ => return Ok(out),
            }
        }
        Ok(out)
    }

    /// Everything "0 writes" compares for one trade (spec req 7).
    pub fn snapshot(&self, trade: i64) -> R<Snapshot> {
        let t = self.trade(trade)?;
        let events = self.trade_events(trade)?;
        Ok(Snapshot {
            version: t.version,
            qty_e4: t.qty_e4,
            bars: t.bar_count()?,
            settlements: self.settlements(trade)?.len(),
            notes: self.notes(trade)?.len(),
            business_events: events.iter().filter(|e| !is_ask_event(e)).count(),
            pack_events: events.iter().filter(|e| is_pack_event(e)).count(),
        })
    }
}

/// The event's action name (`action`, else `kind`, else `type`).
pub fn event_action(ev: &Value) -> String {
    ["action", "kind", "type"]
        .iter()
        .find_map(|k| ev.get(k).and_then(Value::as_str))
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// An ask event: allowed before the answer (HLD v0.27 §2).
pub fn is_ask_event(ev: &Value) -> bool {
    event_action(ev).starts_with("ask")
}

/// A pack-list part or pack-list ask event.
pub fn is_pack_event(ev: &Value) -> bool {
    let a = event_action(ev);
    a.contains("pack")
}

/// The HTTP-visible state "0 writes" compares (spec req 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub version: i64,
    pub qty_e4: i64,
    pub bars: usize,
    pub settlements: usize,
    pub notes: usize,
    /// Events on the trade other than ask events.
    pub business_events: usize,
    pub pack_events: usize,
}

/// `Err` unless `after` shows 0 writes since `before`.
pub fn no_writes(what: &str, before: &Snapshot, after: &Snapshot) -> R<()> {
    check(
        before == after,
        format!("{what}: want 0 writes, but {before:?} became {after:?}"),
    )
}

/// One record of the stub's `GET /test/sends`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Send {
    pub seq: i64,
    pub kind: String,
    pub phone: String,
    pub message: String,
    pub message_id: String,
}

impl Send {
    pub fn to(&self, chat: &str) -> bool {
        chat_key(&self.phone) == chat_key(chat)
    }

    /// A pack-list part or a pack-list ask.
    pub fn is_pack(&self) -> bool {
        self.kind.contains("file") || self.message.to_ascii_lowercase().contains("pack")
    }
}

/// The fake WA bridge's test routes.
#[derive(Debug, Clone, Copy)]
pub struct Stub {
    pub addr: SocketAddr,
}

impl Stub {
    fn post(&self, path: &str, body: &str) -> R<Value> {
        let resp = http::request(self.addr, "POST", path, &[], Some(body), TIMEOUT)
            .map_err(|e| E2eError(format!("stub POST {path}: {e}")))?;
        if resp.status != 200 {
            return fail(format!(
                "stub POST {path} -> {}: {}",
                resp.status,
                text(&resp)
            ));
        }
        json::parse(&resp.body).map_err(|e| E2eError(format!("stub POST {path}: {e}")))
    }

    /// `POST /test/reset`: clears the send records.
    pub fn reset(&self) -> R<()> {
        self.post("/test/reset", "{}").map(|_| ())
    }

    /// `GET /test/sends`.
    pub fn sends(&self) -> R<Vec<Send>> {
        let resp = http::request(self.addr, "GET", "/test/sends", &[], None, TIMEOUT)
            .map_err(|e| E2eError(format!("stub GET /test/sends: {e}")))?;
        if resp.status != 200 {
            return fail(format!("stub GET /test/sends -> {}", resp.status));
        }
        let v = json::parse(&resp.body).map_err(|e| E2eError(format!("/test/sends: {e}")))?;
        let rows = v
            .items()
            .or_else(|| v.get("sends").and_then(Value::items))
            .ok_or_else(|| E2eError(format!("/test/sends is not a list: {}", short(&v))))?;
        Ok(rows
            .iter()
            .map(|rec| {
                let field = |k: &str| {
                    rec.get("fields")
                        .and_then(|f| f.get(k))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                };
                let message = match field("message") {
                    m if m.is_empty() => field("caption"),
                    m => m,
                };
                Send {
                    seq: rec.get("seq").and_then(Value::as_i64).unwrap_or(0),
                    kind: rec
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    phone: field("phone"),
                    message,
                    message_id: rec
                        .get("message_id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                }
            })
            .collect())
    }

    /// Records sent to `chat`.
    pub fn sends_to(&self, chat: &str) -> R<Vec<Send>> {
        Ok(self.sends()?.into_iter().filter(|s| s.to(chat)).collect())
    }

    /// Delivers one inbound GOWA group message from `from_phone` in `chat`
    /// to the bridge. A reply names the message it quotes in
    /// `replied_to_id`. Returns the inbound message id.
    pub fn inbound(
        &self,
        chat: &str,
        from_phone: &str,
        body: &str,
        reply_to: Option<&str>,
    ) -> R<String> {
        let id = format!("U322{}", tag());
        let reply = reply_to
            .map(|r| format!(r#","replied_to_id":{}"#, quote(r)))
            .unwrap_or_default();
        let payload = format!(
            r#"{{"payload":{{"event":"message","payload":{{"id":{},"chat_id":{},"from":{},"from_name":"LKS Member","is_from_me":false,"body":{}{reply}}}}}}}"#,
            quote(&id),
            quote(chat),
            quote(&format!("{from_phone}@s.whatsapp.net")),
            quote(body),
        );
        let v = self.post("/test/webhook", &payload)?;
        match v.get("bridge_status").and_then(Value::as_i64) {
            Some(s) if (200..300).contains(&s) => Ok(id),
            other => fail(format!(
                "bridge answered the inbound webhook with {other:?}"
            )),
        }
    }
}

/// Fake clock on core and bridge, moved together.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    pub core: SocketAddr,
    pub bridge: SocketAddr,
}

pub const CLOCK_PATH: &str = "/v1/test/clock";

impl Clock {
    /// Wall clock to `rfc3339` (UTC) on both.
    pub fn set(&self, rfc3339: &str) -> R<()> {
        let body = format!(r#"{{"set":{}}}"#, quote(rfc3339));
        for (name, addr) in [(fixture::CORE, self.core), (fixture::BRIDGE, self.bridge)] {
            let resp = http::request(addr, "POST", CLOCK_PATH, &[], Some(&body), TIMEOUT)
                .map_err(|e| E2eError(format!("{name} {CLOCK_PATH}: {e}")))?;
            if !resp.is_success() {
                return fail(format!(
                    "{name} POST {CLOCK_PATH} {body} -> {}: {}",
                    resp.status,
                    text(&resp)
                ));
            }
        }
        Ok(())
    }
}

/// One live AT's handles: stack ready, stub reset, clock set.
#[derive(Debug, Clone)]
pub struct Ctx {
    pub core: Core,
    pub stub: Stub,
    pub clock: Clock,
    /// LKS Bullion group JID (Settings).
    pub bullion: String,
    /// LKS Delivery group JID (Settings).
    pub delivery: String,
}

impl Ctx {
    /// Waits for core, bridge and stub, applies `notes/seed.sql` (once per
    /// process, [`seed`]), resets the stub and sets the fake clock on core
    /// and bridge to `rfc3339`.
    pub fn start(rfc3339: &str) -> R<Self> {
        let policy = RetryPolicy {
            attempts: NonZeroU32::MIN.saturating_add(29),
            timeout: Duration::from_secs(2),
            pause: Duration::from_millis(500),
        };
        for name in [fixture::CORE, fixture::BRIDGE, fixture::STUB] {
            let svc = SERVICES.iter().find(|s| s.name == name);
            if let Some((addr, path)) = svc.and_then(|s| s.host_addr.zip(s.health_path)) {
                stack::wait_healthy(addr, path, &policy)
                    .map_err(|e| E2eError(format!("{name} not healthy: {e} (D-600, D-601)")))?;
            }
        }
        let legal_entity_id = seed()?;
        let core = Core {
            addr: service(fixture::CORE)?,
            legal_entity_id,
        };
        let stub = Stub {
            addr: service(fixture::STUB)?,
        };
        let clock = Clock {
            core: core.addr,
            bridge: service(fixture::BRIDGE)?,
        };
        stub.reset()?;
        clock.set(rfc3339)?;
        Ok(Self {
            bullion: core.setting_str(fixture::BULLION_JID_KEY)?,
            delivery: core.setting_str(fixture::DELIVERY_JID_KEY)?,
            core,
            stub,
            clock,
        })
    }

    /// The ask record a cut posted in `chat`: the first stub record to it
    /// after `seen` records whose text names `q_no` (or any new one when
    /// `q_no` is `None`, a WA cut whose ask number is not known).
    pub fn ask_in(&self, chat: &str, seen: usize, q_no: Option<&str>) -> R<Send> {
        eventually(
            &format!("settle_prem ask {q_no:?} posted in {chat}"),
            || {
                Ok(self
                    .stub
                    .sends_to(chat)?
                    .into_iter()
                    .skip(seen)
                    .find(|s| q_no.is_none_or(|q| s.message.contains(q))))
            },
        )
    }

    /// Y answers in `chat` as a group reply to `ask` (F12).
    pub fn answer(&self, chat: &str, ask: &Send, text: &str) -> R<()> {
        self.stub
            .inbound(chat, fixture::Y_PHONE, text, Some(&ask.message_id))
            .map(|_| ())
    }
}
