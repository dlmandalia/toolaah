//! Clients for the v0.48 surfaces this suite drives (`04-lld/09-delta-v048-
//! api.md` §1, `04-lld/08-delta-v042-api.md` §1):
//!
//! * [`Iq`]: core as the UI (`X-Source: ui`, no token, FR-1): invoices,
//!   FR-156 bind prompt and confirm, ask escalate, banners, `dest_jid`, plus
//!   the reads the suite needs to see state.
//! * [`Bridge`]: core as the WA bridge (`X-Source: wa` + bearer token): the
//!   outbox pull (= claim / handoff) and `/ack`, `/fail`, `/unknown`.
//!
//! Every route and body shape used is written once, here. Where v0.48 names
//! no read route (invoice state, outbox rows per ask, invoice adjusts, ask
//! lookup), the shape assumed is written next to the call and listed in
//! `evidence/U3.29/defects.md`; when U2.50's `paths/invoice.yaml` /
//! `paths/query_escalate.yaml` land with other names, change them here only.
//! JSON bodies are built with [`obj`] (the outbound `json!` macro is not in
//! textual scope: `invoice_query` registers before `outbound`).

use std::collections::BTreeMap;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use crate::outbound::api::{E2eError, R, Send, digits, fail, list, random_u64};
use crate::outbound::http::{self, Response};
use crate::outbound::json::{Map, Value};

/// Declared UI actor (Q9 phase 1: user name + device id; FR-2).
pub const UI_ACTOR: &str = "holdout-e2e/u329-device";
/// `dest_jid.class` of Dipen's private chat (data §1).
pub const DIPEN_ADMIN: &str = "dipen_admin";
/// `dest_jid.class` of the LKS group (data §1).
pub const LKS_GROUP: &str = "lks_group";
/// Outbox kind of an escalate send (data §1).
pub const QE_KIND: &str = "query_escalate";
/// The only `gowa_presend_class` row seeded until G5 (api §1, M4).
pub const SEEDED_PRESEND_CLASS: &str = "local_log";

// ---------------------------------------------------------------------
// Pure helpers (unit-tested in tests.rs)
// ---------------------------------------------------------------------

/// An object from `(key, value)` pairs; a later key wins.
pub fn obj(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(k.to_string(), v);
    }
    Value::Object(m)
}

/// An integer member: JSON number or a decimal string (ids may be strings).
pub fn int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn need_int(v: &Value, key: &str, what: &str) -> R<i64> {
    v.get(key)
        .and_then(int)
        .ok_or_else(|| E2eError(format!("{what} without integer `{key}`: {v}")))
}

fn need_str<'a>(v: &'a Value, key: &str, what: &str) -> R<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| E2eError(format!("{what} without string `{key}`: {v}")))
}

/// `code_num` of an RFC 9457 problem body (`core-v1.yaml` Problem).
pub fn problem_code(body: &Value) -> Option<i64> {
    body.get("code_num").and_then(int)
}

/// `POST /v1/invoices` body (api §1 ingest). `net_rate_paise` is the
/// net-rate unit the adjust delta is computed on (api §3).
pub fn ingest_body(issuer_id: i64, invoice_no: &str, party_id: i64, booking_id: i64, net_rate_paise: i64) -> Value {
    obj(vec![
        ("issuer_id", issuer_id.into()),
        ("invoice_no", invoice_no.into()),
        ("party_id", party_id.into()),
        ("booking_id", booking_id.into()),
        (
            "payload",
            obj(vec![
                ("invoice_no", invoice_no.into()),
                ("net_rate_paise", net_rate_paise.to_string().into()),
                ("source", "holdout-e2e U3.29".into()),
            ]),
        ),
    ])
}

/// `POST /v1/invoices/{id}/current` body.
pub fn current_body(expected_version: i64) -> Value {
    obj(vec![
        ("expected_version", expected_version.into()),
        ("actor", UI_ACTOR.into()),
    ])
}

/// `POST /v1/invoices/{new}/bind-prompt` body.
pub fn prompt_body(old_invoice_id: i64) -> Value {
    obj(vec![("old_invoice_id", old_invoice_id.into())])
}

/// `POST /v1/invoices/confirm` body. `expected_versions` is
/// `{old: v, new: v}` (assumed shape; api §1 names the field only).
pub fn confirm_body(old: i64, new: i64, token: &str, old_version: i64, new_version: i64) -> Value {
    obj(vec![
        ("old_invoice_id", old.into()),
        ("new_invoice_id", new.into()),
        ("bind_token", token.into()),
        (
            "expected_versions",
            obj(vec![
                ("old", old_version.into()),
                ("new", new_version.into()),
            ]),
        ),
        ("actor", UI_ACTOR.into()),
    ])
}

/// `POST /v1/asks/{id}/escalate` body.
pub fn escalate_body() -> Value {
    obj(vec![("actor", UI_ACTOR.into())])
}

/// `PUT /v1/dest-jid/{jid}` body; `class: ""` deletes (api §1).
pub fn dest_jid_body(class: &str, expected_version: i64) -> Value {
    obj(vec![
        ("class", class.into()),
        ("expected_version", expected_version.into()),
        ("actor", UI_ACTOR.into()),
    ])
}

/// `POST /v1/wa/outbox/{id}/fail` body: the seeded class, definitive.
pub fn fail_body(attempt_no: i64) -> Value {
    obj(vec![
        ("reason", "holdout-e2e pre-send failure".into()),
        ("class", SEEDED_PRESEND_CLASS.into()),
        ("definitive", true.into()),
        ("attempt_no", attempt_no.into()),
    ])
}

/// `POST /v1/wa/outbox/{id}/unknown` body.
pub fn unknown_body(attempt_no: i64) -> Value {
    obj(vec![
        ("reason", "holdout-e2e send outcome unknown".into()),
        ("phase", "ATTEMPTING".into()),
        ("attempt_no", attempt_no.into()),
    ])
}

/// `POST /v1/wa/outbox/{id}/ack` body (v0.42 api §1 / `wa.yaml`).
pub fn ack_body(gowa_msg_id: &str, at_rfc3339: &str, lease_token: Option<&str>) -> Value {
    let mut pairs = vec![
        ("gowa_msg_id", gowa_msg_id.into()),
        ("sent_at", at_rfc3339.into()),
        ("t0", at_rfc3339.into()),
        ("t1", at_rfc3339.into()),
        ("t7", at_rfc3339.into()),
    ];
    if let Some(t) = lease_token {
        pairs.push(("lease_token", t.into()));
    }
    obj(pairs)
}

/// The FR-156 prompt text names this pair: `Inv <new> replaces <old>?`.
pub fn prompt_names_pair(prompt: &str, new_no: &str, old_no: &str) -> bool {
    prompt.contains(&format!("Inv {new_no} replaces {old_no}?"))
}

/// The 200 escalate result `{ask:'ESCALATED', banner_id, outbox_id}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Escalated {
    pub banner_id: i64,
    pub outbox_id: i64,
}

pub fn parse_escalated(v: &Value) -> R<Escalated> {
    let ask = v.get("ask").and_then(|a| a.as_str().or_else(|| a.get("state").and_then(Value::as_str)));
    if ask != Some("ESCALATED") {
        return fail(format!("escalate reply without ask ESCALATED: {v}"));
    }
    Ok(Escalated {
        banner_id: need_int(v, "banner_id", "escalate reply")?,
        outbox_id: need_int(v, "outbox_id", "escalate reply")?,
    })
}

/// One `dest_jid` row (`GET /v1/dest-jid`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DestJid {
    pub jid: String,
    pub class: String,
    pub version: i64,
}

pub fn parse_dest_jids(v: &Value) -> R<Vec<DestJid>> {
    list(v)?
        .iter()
        .map(|row| {
            Ok(DestJid {
                jid: need_str(row, "jid", "dest_jid row")?.to_string(),
                class: need_str(row, "class", "dest_jid row")?.to_string(),
                version: need_int(row, "allowlist_version", "dest_jid row")?,
            })
        })
        .collect()
}

/// JIDs of one class.
pub fn jids_of(rows: &[DestJid], class: &str) -> Vec<String> {
    rows.iter()
        .filter(|r| r.class == class)
        .map(|r| r.jid.clone())
        .collect()
}

/// Stub sends whose recipient is one of `jids` (compared as digits, so
/// `9198..@s.whatsapp.net` matches `+91 98..`).
pub fn sends_to_jids(sends: &[Send], jids: &[String]) -> Vec<Send> {
    let want: Vec<String> = jids.iter().map(|j| digits(j)).filter(|d| !d.is_empty()).collect();
    sends
        .iter()
        .filter(|s| want.contains(&digits(&s.phone)))
        .cloned()
        .collect()
}

/// Stub sends to any JID `dest_jid` classes `dipen_admin` (FR-150 count).
pub fn dipen_admin_sends(sends: &[Send], dest: &[DestJid]) -> Vec<Send> {
    sends_to_jids(sends, &jids_of(dest, DIPEN_ADMIN))
}

/// One outbox row of kind `query_escalate`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QeRow {
    pub id: i64,
    pub state: String,
    pub ask_id: Option<i64>,
}

pub fn parse_qe_rows(v: &Value) -> R<Vec<QeRow>> {
    list(v)?
        .iter()
        .filter(|row| row.get("kind").and_then(Value::as_str).is_none_or(|k| k == QE_KIND))
        .map(|row| {
            Ok(QeRow {
                id: need_int(row, "id", "outbox row")?,
                state: need_str(row, "state", "outbox row")?.to_string(),
                ask_id: row.get("ask_id").and_then(int),
            })
        })
        .collect()
}

/// The ask raised for inbound WA message `msg_id`, from `/v1/pending` items:
/// a row whose `msg_id` / `source_msg_id` / `wa_msg_id` is `msg_id`; the ask
/// id is `ask_id`, else `id`.
pub fn find_ask_for_msg(items: &[Value], msg_id: &str) -> Option<i64> {
    items.iter().find_map(|it| {
        let hit = ["msg_id", "source_msg_id", "wa_msg_id"]
            .iter()
            .any(|k| it.get(k).and_then(Value::as_str) == Some(msg_id));
        if hit {
            it.get("ask_id").and_then(int).or_else(|| it.get("id").and_then(int))
        } else {
            None
        }
    })
}

/// Every money member of a record, flattened with dotted paths: keys that
/// name an amount (`paise`, `rupee`, `amount`, `qty`, `net`, `rate`,
/// `total`, `tax`, `tds`). Used to show posted amounts are not rewritten
/// (FR-154).
pub fn money_fields(v: &Value) -> BTreeMap<String, Value> {
    fn walk(prefix: &str, v: &Value, out: &mut BTreeMap<String, Value>) {
        if let Value::Object(o) = v {
            for (k, child) in o {
                let path = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                let lk = k.to_ascii_lowercase();
                let money = [
                    "paise", "rupee", "amount", "qty", "net", "rate", "total", "tax", "tds",
                ]
                .iter()
                .any(|w| lk.contains(w));
                if money {
                    out.insert(path, child.clone());
                } else if matches!(child, Value::Object(_)) {
                    walk(&path, child, out);
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    walk("", v, &mut out);
    out
}

/// `true` for an FR-2 event that records an escalate (`action` / `type` /
/// `event` names it).
pub fn is_escalate_event(ev: &Value) -> bool {
    ["action", "type", "event"].iter().any(|k| {
        ev.get(k)
            .and_then(Value::as_str)
            .is_some_and(|a| a.to_ascii_lowercase().contains("escalat"))
    })
}

/// Highest stub send `seq` (0 for an empty log).
pub fn max_seq(sends: &[Send]) -> i64 {
    sends.iter().map(|s| s.seq).max().unwrap_or(0)
}

/// One item of `GET /v1/wa/outbox` (the pull claims it: handoff).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pulled {
    pub id: i64,
    pub kind: String,
    pub attempt_no: i64,
    pub lease_token: Option<String>,
    pub ask_id: Option<i64>,
}

pub fn parse_pulled(v: &Value) -> R<Vec<Pulled>> {
    list(v)?
        .iter()
        .map(|it| {
            Ok(Pulled {
                id: need_int(it, "id", "outbox pull item")?,
                kind: it.get("kind").and_then(Value::as_str).unwrap_or("").to_string(),
                attempt_no: it.get("attempt_no").and_then(int).unwrap_or(1),
                lease_token: it
                    .get("lease_token")
                    .or_else(|| it.get("claim_key"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
                ask_id: it.get("ask_id").and_then(int),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------

/// A reply with its status and (possibly empty) JSON body.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub what: String,
    pub status: u16,
    pub body: Value,
}

impl Reply {
    fn from(what: String, resp: &Response) -> R<Self> {
        let body = if resp.body.is_empty() {
            Value::Null
        } else {
            resp.json().map_err(|e| {
                E2eError(format!(
                    "{what} -> {}: reply not JSON ({e}): {}",
                    resp.status,
                    resp.text().chars().take(300).collect::<String>()
                ))
            })?
        };
        Ok(Self {
            what,
            status: resp.status,
            body,
        })
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn code(&self) -> Option<i64> {
        problem_code(&self.body)
    }

    /// The body of a 2xx reply, else an error naming the call.
    pub fn ok(self) -> R<Value> {
        if self.is_success() {
            Ok(self.body)
        } else {
            fail(format!("{} -> {}: {}", self.what, self.status, self.body))
        }
    }

    /// Exactly `status` (and `code_num` when given), else an error.
    pub fn expect(self, status: u16, code: Option<i64>) -> R<Value> {
        if self.status == status && (code.is_none() || self.code() == code) {
            Ok(self.body)
        } else {
            fail(format!(
                "{}: expected {status}{}, got {}: {}",
                self.what,
                code.map(|c| format!(" / code_num {c}")).unwrap_or_default(),
                self.status,
                self.body
            ))
        }
    }
}

fn call(
    addr: SocketAddr,
    timeout: Duration,
    method: &str,
    path: &str,
    headers: Vec<(&str, String)>,
    key: Option<&str>,
    body: Option<&Value>,
) -> R<Reply> {
    let mut headers = headers;
    if method != "GET" {
        let key = key.map_or_else(|| format!("ho-{:016x}", random_u64()), str::to_string);
        headers.push(("Idempotency-Key", key));
    }
    let what = format!("core {method} {path}");
    let resp = http::request(addr, method, path, &headers, body, timeout)
        .map_err(|e| E2eError(format!("{what}: {e}")))?;
    Reply::from(what, &resp)
}

/// Pages through a `{items, next_cursor}` list route.
fn all_pages(mut get: impl FnMut(Option<&str>) -> R<Value>) -> R<Vec<Value>> {
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..100 {
        let v = get(cursor.as_deref())?;
        out.extend(list(&v)?.iter().cloned());
        match v.get("next_cursor").and_then(Value::as_str) {
            Some(c) if !c.is_empty() && cursor.as_deref() != Some(c) => cursor = Some(c.to_string()),
            _ => return Ok(out),
        }
    }
    Ok(out)
}

fn with_cursor(path: &str, cursor: Option<&str>) -> String {
    match cursor {
        None => path.to_string(),
        Some(c) if path.contains('?') => format!("{path}&cursor={c}"),
        Some(c) => format!("{path}?cursor={c}"),
    }
}

/// One invoice as read back.
#[derive(Debug, Clone, PartialEq)]
pub struct Invoice {
    pub id: i64,
    pub status: String,
    pub version: i64,
    pub raw: Value,
}

/// Core as the UI (`X-Source: ui`, no token, FR-1).
#[derive(Debug, Clone, Copy)]
pub struct Iq {
    pub addr: SocketAddr,
    pub timeout: Duration,
}

impl Iq {
    pub fn with_timeout(self, timeout: Duration) -> Self {
        Self { timeout, ..self }
    }

    pub fn req(&self, method: &str, path: &str, key: Option<&str>, body: Option<&Value>) -> R<Reply> {
        let headers = vec![("X-Source", "ui".to_string()), ("X-Actor", UI_ACTOR.to_string())];
        call(self.addr, self.timeout, method, path, headers, key, body)
    }

    fn get(&self, path: &str) -> R<Value> {
        self.req("GET", path, None, None)?.ok()
    }

    /// First issuer (`GET /v1/issuers`); the stack seeds at least one.
    pub fn issuer_id(&self) -> R<i64> {
        let v = self.get("/v1/issuers")?;
        let first = list(&v)?
            .first()
            .cloned()
            .ok_or_else(|| E2eError("GET /v1/issuers returned no issuer".into()))?;
        need_int(&first, "id", "issuer")
    }

    /// Ingest: 201 `{id, status:'RECEIVED'}`.
    pub fn ingest(&self, issuer: i64, no: &str, party: i64, booking: i64, net_rate_paise: i64) -> R<i64> {
        let body = ingest_body(issuer, no, party, booking, net_rate_paise);
        let v = self.req("POST", "/v1/invoices", None, Some(&body))?.expect(201, None)?;
        if v.get("status").and_then(Value::as_str) != Some("RECEIVED") {
            return fail(format!("ingest of {no} did not answer RECEIVED: {v}"));
        }
        need_int(&v, "id", "ingest reply")
    }

    pub fn make_current(&self, id: i64, expected_version: i64) -> R<Reply> {
        self.req(
            "POST",
            &format!("/v1/invoices/{id}/current"),
            None,
            Some(&current_body(expected_version)),
        )
    }

    /// Invoice read. ASSUMED route `GET /v1/invoices/{id}` -> `{id, status,
    /// version, invoice_no, ...}` (no read route in api §1; defects.md D1).
    pub fn invoice(&self, id: i64) -> R<Invoice> {
        let v = self.get(&format!("/v1/invoices/{id}"))?;
        Ok(Invoice {
            id: need_int(&v, "id", "invoice")?,
            status: need_str(&v, "status", "invoice")?.to_string(),
            version: need_int(&v, "version", "invoice")?,
            raw: v,
        })
    }

    /// Adjust rows naming `old` -> `new`. ASSUMED read: `GET
    /// /v1/invoices/{old}` member `adjusts: [{id, old_invoice_id,
    /// new_invoice_id, delta_paise}]` (defects.md D2).
    pub fn adjusts(&self, old: i64, new: i64) -> R<Vec<Value>> {
        let inv = self.invoice(old)?;
        let arr = match inv.raw.get("adjusts") {
            Some(Value::Array(a)) => a.clone(),
            _ => return fail(format!("invoice {old} read has no `adjusts` list: {}", inv.raw)),
        };
        Ok(arr
            .into_iter()
            .filter(|a| {
                a.get("old_invoice_id").and_then(int) == Some(old)
                    && a.get("new_invoice_id").and_then(int) == Some(new)
            })
            .collect())
    }

    /// FR-156 prompt -> `(status, token, prompt)`; 201 first, 200 repeat.
    pub fn bind_prompt(&self, new: i64, old: i64) -> R<(u16, String, String)> {
        let r = self.req(
            "POST",
            &format!("/v1/invoices/{new}/bind-prompt"),
            None,
            Some(&prompt_body(old)),
        )?;
        let status = r.status;
        let v = r.ok()?;
        Ok((
            status,
            need_str(&v, "token", "bind-prompt reply")?.to_string(),
            need_str(&v, "prompt", "bind-prompt reply")?.to_string(),
        ))
    }

    pub fn confirm(&self, old: i64, new: i64, token: &str, versions: (i64, i64), key: &str) -> R<Reply> {
        let body = confirm_body(old, new, token, versions.0, versions.1);
        self.req("POST", "/v1/invoices/confirm", Some(key), Some(&body))
    }

    pub fn escalate(&self, ask: i64, key: &str) -> R<Reply> {
        self.req(
            "POST",
            &format!("/v1/asks/{ask}/escalate"),
            Some(key),
            Some(&escalate_body()),
        )
    }

    /// Banners for one ask (`GET /v1/banners`, paged; rows carry `ask_id`).
    pub fn banners_for(&self, ask: i64) -> R<Vec<Value>> {
        let all = all_pages(|c| self.get(&with_cursor("/v1/banners", c)))?;
        Ok(all
            .into_iter()
            .filter(|b| b.get("ask_id").and_then(int) == Some(ask))
            .collect())
    }

    /// `GET /v1/dest-jid` (budgets §1 "banners / dest-jid GET").
    pub fn dest_jids(&self) -> R<Vec<DestJid>> {
        let all = all_pages(|c| self.get(&with_cursor("/v1/dest-jid", c)))?;
        parse_dest_jids(&Value::Array(all))
    }

    pub fn put_dest_jid(&self, jid: &str, class: &str, expected_version: i64) -> R<Reply> {
        self.req(
            "PUT",
            &format!("/v1/dest-jid/{jid}"),
            None,
            Some(&dest_jid_body(class, expected_version)),
        )
    }

    /// `query_escalate` outbox rows of one ask. ASSUMED route `GET
    /// /v1/outbox?kind=query_escalate&ask_id=` -> `{items:[{id, kind,
    /// state, ask_id}]}` (defects.md D3).
    pub fn qe_rows(&self, ask: i64) -> R<Vec<QeRow>> {
        let path = format!("/v1/outbox?kind={QE_KIND}&ask_id={ask}");
        let all = all_pages(|c| self.get(&with_cursor(&path, c)))?;
        Ok(parse_qe_rows(&Value::Array(all))?
            .into_iter()
            .filter(|r| r.ask_id.is_none_or(|a| a == ask))
            .collect())
    }

    /// FR-2 events of one object (`GET /v1/events`, paged).
    pub fn events(&self, object_type: &str, id: i64) -> R<Vec<Value>> {
        let path = format!("/v1/events?object_type={object_type}&object_id={id}&limit=200");
        all_pages(|c| self.get(&with_cursor(&path, c)))
    }

    /// The OPEN ask raised by inbound message `msg_id`, if listed yet
    /// (`GET /v1/pending`; defects.md D4).
    pub fn ask_for_msg(&self, msg_id: &str) -> R<Option<i64>> {
        let all = all_pages(|c| self.get(&with_cursor("/v1/pending?limit=200", c)))?;
        Ok(find_ask_for_msg(&all, msg_id))
    }

    pub fn trade(&self, id: i64) -> R<Value> {
        self.get(&format!("/v1/trades/{id}"))
    }

    /// FR-124 qty cut (`05-delta-v027-notes.md` §2) -> the `settle_prem` ask.
    pub fn qty_cut(&self, trade: i64, qty_e4_kg: i64, sqoff_mcx_paise: i64) -> R<i64> {
        let body = obj(vec![
            (
                "qty",
                obj(vec![
                    ("value", qty_e4_kg.to_string().into()),
                    ("unit_code", "kg".into()),
                ]),
            ),
            ("sqoff_mcx_paise", sqoff_mcx_paise.to_string().into()),
        ]);
        let v = self
            .req("POST", &format!("/v1/trades/{trade}/qty-cut"), None, Some(&body))?
            .expect(202, None)?;
        match v.get("ask") {
            Some(a) => int(a)
                .or_else(|| a.get("id").and_then(int))
                .ok_or_else(|| E2eError(format!("qty-cut reply ask without id: {v}"))),
            None => fail(format!("qty-cut reply without ask: {v}")),
        }
    }

    /// Group confirm of an ask (`POST /v1/asks/{id}/answer`).
    pub fn answer_confirm(&self, ask: i64) -> R<()> {
        let body = obj(vec![("answer", obj(vec![("confirm", true.into())]))]);
        self.req("POST", &format!("/v1/asks/{ask}/answer"), None, Some(&body))?
            .ok()
            .map(|_| ())
    }

    /// Settlements of one trade (`GET /v1/settlements?trade_id=`).
    pub fn settlements_for(&self, trade: i64) -> R<Vec<Value>> {
        let all = all_pages(|c| self.get(&with_cursor(&format!("/v1/settlements?trade_id={trade}"), c)))?;
        Ok(all
            .into_iter()
            .filter(|s| s.get("trade_id").and_then(int) == Some(trade))
            .collect())
    }

    pub fn settlement(&self, id: i64) -> R<Value> {
        self.get(&format!("/v1/settlements/{id}"))
    }

    /// DNs of one settlement (`GET /v1/notes?type=DN`).
    pub fn dns_for_settlement(&self, settlement: i64) -> R<Vec<Value>> {
        let all = all_pages(|c| self.get(&with_cursor("/v1/notes?type=DN", c)))?;
        Ok(all
            .into_iter()
            .filter(|n| n.get("settlement_id").and_then(int) == Some(settlement))
            .collect())
    }

    pub fn note(&self, id: i64) -> R<Value> {
        self.get(&format!("/v1/notes/{id}"))
    }
}

/// Core as the WA bridge (`X-Source: wa` + `Authorization: Bearer`).
#[derive(Debug, Clone)]
pub struct Bridge {
    pub addr: SocketAddr,
    pub timeout: Duration,
    token: String,
}

/// Where the bridge token is read from: `TOOLAAH_E2E_CORE_TOKEN_FILE`, else
/// the dummy secret `tests/.secrets/core_token` (03-hld-test §2).
pub fn core_token_path() -> PathBuf {
    std::env::var_os("TOOLAAH_E2E_CORE_TOKEN_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo_root().join("tests").join(".secrets").join("core_token"))
}

/// Repo root (two levels above this crate's manifest).
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

impl Bridge {
    pub fn new(addr: SocketAddr, timeout: Duration) -> R<Self> {
        let path = core_token_path();
        let token = fs::read_to_string(&path)
            .map_err(|e| E2eError(format!("bridge token {}: {e}", path.display())))?
            .trim()
            .to_string();
        if token.is_empty() {
            return fail(format!("bridge token {} is empty", path.display()));
        }
        Ok(Self {
            addr,
            timeout,
            token,
        })
    }

    fn req(&self, method: &str, path: &str, body: Option<&Value>) -> R<Reply> {
        let headers = vec![
            ("X-Source", "wa".to_string()),
            ("Authorization", format!("Bearer {}", self.token)),
        ];
        call(self.addr, self.timeout, method, path, headers, None, body)
    }

    /// One pull (`GET /v1/wa/outbox?wait_ms=`): every item is now claimed.
    pub fn pull(&self, wait_ms: u64) -> R<Vec<Pulled>> {
        let v = self.req("GET", &format!("/v1/wa/outbox?wait_ms={wait_ms}"), None)?.ok()?;
        parse_pulled(&v)
    }

    pub fn ack(&self, id: i64, lease_token: Option<&str>) -> R<Reply> {
        let body = ack_body(&format!("HOLDOUT{:016X}", random_u64()), "2026-11-30T05:00:00Z", lease_token);
        self.req("POST", &format!("/v1/wa/outbox/{id}/ack"), Some(&body))
    }

    pub fn fail(&self, id: i64, attempt_no: i64) -> R<Reply> {
        self.req("POST", &format!("/v1/wa/outbox/{id}/fail"), Some(&fail_body(attempt_no)))
    }

    pub fn unknown(&self, id: i64, attempt_no: i64) -> R<Reply> {
        self.req(
            "POST",
            &format!("/v1/wa/outbox/{id}/unknown"),
            Some(&unknown_body(attempt_no)),
        )
    }
}
