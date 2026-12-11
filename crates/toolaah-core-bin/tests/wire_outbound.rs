//! U2.45 `wire/outbound.rs`: products, payable wording, LKS allowlist, `outbox.trading_day_end`,
//! the outbound gate (get, close, open) and the held outbox (list, one-id release and drop)
//! (04-lld/06-delta-v032-data.md §4; paths/outbound.yaml; FR-133, FR-134, FR-135; ADR-021).
//! The settings routes run the U2.41 `outbound_gate` functions over an in-memory `Settings`; the
//! held outbox is a test double of the `HeldOutbox` seam. 2012 is HTTP 400 and 2011 is HTTP 409
//! (contracts/errors.toml, CR-047).
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderValue, Request, StatusCode};
use serde_json::{Value, json};
use toolaah_api::routes::wa::BridgeAuth;
use toolaah_core_bin::wire::outbound::{GateKey, HeldOutbox, HeldRow, HeldState, router};
use toolaah_outbox::handoff::DestClass;
use toolaah_ports::{Error, ErrorCode, Setting, Settings, WriteCtx};
use toolaah_settings::outbound_gate::{GateState, read_gate};
use toolaah_types::{OutboxId, PartyId, Version};
use tower::ServiceExt;

const TOKEN: &str = "bridge-token";
/// The router's `X-Gate-Key` (CR-093). Never printed by an assertion.
const GATE_KEY: &str = "gate-key-7f3a91";

struct Auth;

impl BridgeAuth for Auth {
    fn verify(&self, token: &str) -> bool {
        token == TOKEN
    }
}

/// One `Settings::set` as the port saw it.
#[derive(Clone, Debug)]
struct SetCall {
    actor: String,
    key: String,
    value: String,
}

/// In-memory M04 settings: `set` checks `expected` against the current `ver` (0 when missing).
#[derive(Default)]
struct MemSettings {
    rows: Mutex<HashMap<String, (i32, String)>>,
    sets: Mutex<Vec<SetCall>>,
}

impl MemSettings {
    fn seed(&self, key: &str, ver: i32, value: Value) {
        self.rows
            .lock()
            .unwrap()
            .insert(key.to_string(), (ver, value.to_string()));
    }

    fn sets(&self) -> Vec<SetCall> {
        self.sets.lock().unwrap().clone()
    }
}

#[async_trait]
impl Settings for MemSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        match self.rows.lock().unwrap().get(key) {
            Some((ver, value)) => Ok(Setting::new(key, Version::new(*ver), value.as_str())),
            None => Err(Error::new(ErrorCode::NotFound, "setting key not found")),
        }
    }

    async fn set(
        &self,
        ctx: &WriteCtx,
        key: &str,
        expected: Version,
        value: String,
    ) -> Result<Setting, Error> {
        let mut rows = self.rows.lock().unwrap();
        let current = rows.get(key).map_or(0, |(v, _)| *v);
        if current != expected.get() {
            return Err(Error::new(ErrorCode::VersionStale, "stale"));
        }
        self.sets.lock().unwrap().push(SetCall {
            actor: ctx.actor.clone(),
            key: key.to_string(),
            value: value.clone(),
        });
        rows.insert(key.to_string(), (current + 1, value.clone()));
        Ok(Setting::new(key, Version::new(current + 1), value))
    }
}

/// Held-outbox double: release refuses with 2011 while the gate (read from the settings) is CLOSED
/// or the row's party switch is OFF, as U2.44 does.
struct MemHeld {
    settings: Arc<MemSettings>,
    rows: Mutex<Vec<HeldRow>>,
    switch_on: Mutex<HashMap<PartyId, bool>>,
    lists: AtomicUsize,
    releases: AtomicUsize,
    drops: AtomicUsize,
    sends: AtomicUsize,
}

impl HeldOutbox for MemHeld {
    async fn list(&self) -> Result<Vec<HeldRow>, Error> {
        self.lists.fetch_add(1, Ordering::SeqCst);
        Ok(self.rows.lock().unwrap().clone())
    }

    async fn release(&self, _ctx: &WriteCtx, id: OutboxId) -> Result<String, Error> {
        self.releases.fetch_add(1, Ordering::SeqCst);
        let mut rows = self.rows.lock().unwrap();
        let Some(pos) = rows.iter().position(|r| r.id == id) else {
            return Err(Error::new(ErrorCode::NotFound, "held row not found"));
        };
        let gate = read_gate(&*self.settings)?;
        let switch_off = rows[pos].party_id.is_some_and(|p| {
            !self
                .switch_on
                .lock()
                .unwrap()
                .get(&p)
                .copied()
                .unwrap_or(false)
        });
        if gate.state == GateState::Closed || switch_off {
            return Err(Error::new(ErrorCode::GateStillClosed, "still gated"));
        }
        rows.remove(pos);
        Ok("NEW".to_string())
    }

    async fn drop_row(&self, _ctx: &WriteCtx, id: OutboxId) -> Result<String, Error> {
        self.drops.fetch_add(1, Ordering::SeqCst);
        let mut rows = self.rows.lock().unwrap();
        let Some(pos) = rows.iter().position(|r| r.id == id) else {
            return Err(Error::new(ErrorCode::NotFound, "held row not found"));
        };
        rows.remove(pos);
        Ok("DROPPED".to_string())
    }
}

fn held_row(id: i64, kind: &str, party: i64) -> HeldRow {
    HeldRow {
        id: OutboxId::new(id),
        kind: kind.to_string(),
        state: HeldState::Gated,
        party_id: Some(PartyId::new(party)),
        dest_class: Some(DestClass::WaJid),
        held_at: "2026-12-04T10:00:00Z".to_string(),
    }
}

struct Fx {
    settings: Arc<MemSettings>,
    held: Arc<MemHeld>,
    gate_key: GateKey,
}

impl Fx {
    fn new() -> Fx {
        let settings = Arc::new(MemSettings::default());
        let held = Arc::new(MemHeld {
            settings: settings.clone(),
            rows: Mutex::new(Vec::new()),
            switch_on: Mutex::new(HashMap::new()),
            lists: AtomicUsize::new(0),
            releases: AtomicUsize::new(0),
            drops: AtomicUsize::new(0),
            sends: AtomicUsize::new(0),
        });
        Fx {
            settings,
            held,
            gate_key: GateKey::new(GATE_KEY.to_owned()),
        }
    }

    /// Gate CLOSED at `ver` with client row 1 (party 1) and supplier row 2 (party 2) held.
    fn closed_with_two_held(ver: i32) -> Fx {
        let fx = Fx::new();
        fx.settings
            .seed("outbound_gate", ver, json!({"state": "CLOSED"}));
        let mut rows = fx.held.rows.lock().unwrap();
        rows.push(held_row(1, "trade_confirm_client", 1));
        rows.push(held_row(2, "trade_confirm_supplier", 2));
        drop(rows);
        fx
    }

    fn open_gate(&self, ver: i32) {
        self.settings.seed(
            "outbound_gate",
            ver,
            json!({"state": "OPEN", "approval_text": "ok"}),
        );
    }

    fn calls(&self) -> (usize, usize) {
        (
            self.held.releases.load(Ordering::SeqCst),
            self.held.drops.load(Ordering::SeqCst),
        )
    }

    async fn call(&self, req: Request<Body>) -> (StatusCode, Option<String>, Value) {
        let settings: Arc<dyn Settings> = self.settings.clone();
        let app = router(
            settings,
            self.held.clone(),
            Arc::new(Auth),
            self.gate_key.clone(),
        );
        let res = app.oneshot(req).await.unwrap();
        let status = res.status();
        let etag = res
            .headers()
            .get("etag")
            .map(|v| v.to_str().unwrap().to_string());
        let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, etag, body)
    }

    async fn get(&self, uri: &str) -> (StatusCode, Option<String>, Value) {
        self.call(
            Request::builder()
                .uri(uri)
                .header("X-Source", "ui")
                .body(Body::empty())
                .unwrap(),
        )
        .await
    }

    async fn send(
        &self,
        method: &str,
        uri: &str,
        actor: &str,
        if_match: Option<i32>,
        body: Option<Value>,
    ) -> (StatusCode, Option<String>, Value) {
        self.send_key(
            method,
            uri,
            actor,
            Some(GATE_KEY.as_bytes()),
            if_match,
            body,
        )
        .await
    }

    /// As `send`, presenting `key` as `X-Gate-Key` (none when `None`).
    async fn send_key(
        &self,
        method: &str,
        uri: &str,
        actor: &str,
        key: Option<&[u8]>,
        if_match: Option<i32>,
        body: Option<Value>,
    ) -> (StatusCode, Option<String>, Value) {
        let mut b = Request::builder()
            .method(method)
            .uri(uri)
            .header("X-Source", "ui")
            .header("X-Actor", actor)
            .header("Idempotency-Key", format!("k-{method}-{uri}"));
        if let Some(k) = key {
            b = b.header("X-Gate-Key", HeaderValue::from_bytes(k).unwrap());
        }
        if let Some(v) = if_match {
            b = b.header("If-Match", v.to_string());
        }
        let body = match body {
            Some(v) => {
                b = b.header("content-type", "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        self.call(b.body(body).unwrap()).await
    }
}

fn silver_gold() -> Value {
    json!([
        {"name": "Silver", "unit": "KG", "peti": true},
        {"name": "Gold", "unit": "10 GM", "peti": false},
    ])
}

#[tokio::test]
async fn at_fr_134_b() {
    let fx = Fx::new();
    fx.settings.seed("product_list", 1, silver_gold());
    let (status, etag, before) = fx.get("/v1/settings/products").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(etag.as_deref(), Some("1"));
    assert_eq!(before["version"], 1);

    let mut list = before["value"].as_array().unwrap().clone();
    list.push(json!({"name": "GOLD995", "unit": "10 GM", "peti": false}));
    let (status, etag, saved) = fx
        .send(
            "PATCH",
            "/v1/settings/products",
            "ui",
            Some(1),
            Some(json!({"value": list})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["version"], 2);
    assert_eq!(etag.as_deref(), Some("2"));

    let (_, _, after) = fx.get("/v1/settings/products").await;
    let names: Vec<&str> = after["value"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Silver", "Gold", "GOLD995"]);
}

#[tokio::test]
async fn products_default_list_reads_at_version_0() {
    let fx = Fx::new();
    let (status, etag, v) = fx.get("/v1/settings/products").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(etag.as_deref(), Some("0"));
    assert_eq!(v, json!({"version": 0, "value": silver_gold()}));
}

#[tokio::test]
async fn settings_patch_without_if_match_is_428_and_no_write() {
    let fx = Fx::new();
    for (uri, value) in [
        ("/v1/settings/products", silver_gold()),
        ("/v1/settings/payable-wording", json!("PAY")),
        ("/v1/settings/lks-allowlist", json!(["1203@g.us"])),
        ("/v1/settings/outbox.trading_day_end", json!("23:30")),
    ] {
        let (status, _, p) = fx
            .send("PATCH", uri, "ui", None, Some(json!({"value": value})))
            .await;
        assert_eq!(status, StatusCode::PRECONDITION_REQUIRED, "{uri}");
        assert_eq!(p["code_num"], 1006);
    }
    assert!(fx.settings.sets().is_empty());
}

#[tokio::test]
async fn settings_stale_if_match_is_409_2001() {
    let fx = Fx::new();
    fx.settings.seed("payable_wording", 3, json!("OLD"));
    let (status, _, p) = fx
        .send(
            "PATCH",
            "/v1/settings/payable-wording",
            "ui",
            Some(2),
            Some(json!({"value": "NEW"})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(p["code_num"], 2001);
}

#[tokio::test]
async fn payable_wording_get_and_patch() {
    let fx = Fx::new();
    let (status, etag, v) = fx.get("/v1/settings/payable-wording").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(etag.as_deref(), Some("0"));
    assert_eq!(
        v["value"],
        "*RTGS PAYABLE AFTER TDS(<rate>) = APPROXIMATELY ₹<amount>*"
    );
    let (status, etag, v) = fx
        .send(
            "PATCH",
            "/v1/settings/payable-wording",
            "ui",
            Some(0),
            Some(json!({"value": "PAY <amount>"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v, json!({"version": 1, "value": "PAY <amount>"}));
    assert_eq!(etag.as_deref(), Some("1"));
    // A blank wording is refused by U2.41 with no write.
    let (status, _, p) = fx
        .send(
            "PATCH",
            "/v1/settings/payable-wording",
            "ui",
            Some(1),
            Some(json!({"value": "  "})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(p["code_num"], 1001);
}

#[tokio::test]
async fn lks_allowlist_get_and_patch_carry_allowlist_version() {
    let fx = Fx::new();
    let (status, _, v) = fx.get("/v1/settings/lks-allowlist").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        v,
        json!({"version": 0, "value": [], "allowlist_version": 0})
    );
    let (status, etag, v) = fx
        .send(
            "PATCH",
            "/v1/settings/lks-allowlist",
            "ui",
            Some(0),
            Some(json!({"value": ["120363@g.us"]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(
        v,
        json!({"version": 1, "value": ["120363@g.us"], "allowlist_version": 1})
    );
    assert_eq!(etag.as_deref(), Some("1"));
}

#[tokio::test]
async fn trading_day_end_get_and_patch_checks_hhmm() {
    let fx = Fx::new();
    let (status, _, v) = fx.get("/v1/settings/outbox.trading_day_end").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v, json!({"version": 0, "value": "00:00"}));
    let (status, _, p) = fx
        .send(
            "PATCH",
            "/v1/settings/outbox.trading_day_end",
            "ui",
            Some(0),
            Some(json!({"value": "24:00"})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(p["code_num"], 1001);
    let (status, _, v) = fx
        .send(
            "PATCH",
            "/v1/settings/outbox.trading_day_end",
            "ui",
            Some(0),
            Some(json!({"value": "23:30"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v, json!({"version": 1, "value": "23:30"}));
}

#[tokio::test]
async fn gate_get_defaults_closed_and_close_bumps_version() {
    let fx = Fx::new();
    let (status, _, v) = fx.get("/v1/settings/outbound-gate").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v, json!({"state": "CLOSED", "gate_version": 0}));

    fx.open_gate(4);
    let (status, _, v) = fx
        .send("POST", "/v1/settings/outbound-gate/close", "ui", None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v, json!({"state": "CLOSED", "gate_version": 5}));
    let (_, _, v) = fx.get("/v1/settings/outbound-gate").await;
    assert_eq!(v, json!({"state": "CLOSED", "gate_version": 5}));
}

#[tokio::test]
async fn at_fr_133_e() {
    let n = 3;
    let fx = Fx::closed_with_two_held(n);
    let (status, _, v) = fx
        .send(
            "POST",
            "/v1/settings/outbound-gate/open",
            "dipen",
            None,
            Some(json!({"confirm": true, "approval_text": "Demo approved, go live"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v, json!({"state": "OPEN", "gate_version": n + 1}));

    let sets = fx.settings.sets();
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].key, "outbound_gate");
    assert_eq!(sets[0].actor, "dipen");
    let stored: Value = serde_json::from_str(&sets[0].value).unwrap();
    assert_eq!(stored["state"], "OPEN");
    assert_eq!(stored["approval_text"], "Demo approved, go live");

    let (status, _, held) = fx.get("/v1/outbox/held").await;
    assert_eq!(status, StatusCode::OK);
    let held = held.as_array().unwrap();
    assert_eq!(held.len(), 2);
    assert_eq!(held[0]["id"], 1);
    assert_eq!(held[1]["id"], 2);
    assert!(held.iter().all(|r| r["state"] == "HELD_GATED"));
    assert_eq!(held[0]["dest_class"], "wa_jid");
    assert_eq!(
        fx.calls(),
        (0, 0),
        "opening the gate releases and drops nothing"
    );
}

#[tokio::test]
async fn open_gate_requires_approval_text() {
    let n = 3;
    let fx = Fx::closed_with_two_held(n);
    for body in [
        json!({}),
        json!({"confirm": false, "approval_text": "ok"}),
        json!({"confirm": true}),
        json!({"confirm": true, "approval_text": "   "}),
    ] {
        let (status, _, p) = fx
            .send(
                "POST",
                "/v1/settings/outbound-gate/open",
                "dipen",
                None,
                Some(body.clone()),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(p["code_num"], 2012, "{body}");
        assert_eq!(p["code"], "APPROVAL_REQUIRED");
        let (_, _, gate) = fx.get("/v1/settings/outbound-gate").await;
        assert_eq!(gate, json!({"state": "CLOSED", "gate_version": n}));
    }
    assert!(
        fx.settings.sets().is_empty(),
        "the gate open call count is 0"
    );

    // A body `actor` never replaces the X-Actor actor.
    let (status, _, _) = fx
        .send(
            "POST",
            "/v1/settings/outbound-gate/open",
            "dipen",
            None,
            Some(json!({"confirm": true, "approval_text": "go", "actor": "someone"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let sets = fx.settings.sets();
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].actor, "dipen");
}

#[tokio::test]
async fn no_bulk_release_endpoint() {
    let fx = Fx::closed_with_two_held(1);
    fx.open_gate(2);
    let cases = [
        ("/v1/outbox/held/release", None),
        ("/v1/outbox/held/release-all", None),
        ("/v1/outbox/held", Some(json!({"ids": [1, 2]}))),
        ("/v1/outbox/held/*/release", None),
    ];
    for (uri, body) in cases {
        let (status, _, _) = fx.send("POST", uri, "ui", None, body).await;
        assert!(
            status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED,
            "{uri}: {status}"
        );
    }
    assert_eq!(fx.calls(), (0, 0));
    let src = include_str!("../src/wire/outbound.rs");
    assert!(!src.contains("release_all") && !src.contains("bulk"));
}

#[tokio::test]
async fn release_one_id_2011_if_still_gated() {
    let fx = Fx::closed_with_two_held(1);
    // Gate CLOSED: 409 / 2011 and the row stays held.
    let (status, _, p) = fx
        .send("POST", "/v1/outbox/held/1/release", "ui", None, None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(p["code_num"], 2011);
    assert_eq!(p["code"], "GATE_STILL_CLOSED");
    assert_eq!(fx.held.rows.lock().unwrap().len(), 2);

    // Gate OPEN but party 1's switch OFF: still 409 / 2011.
    fx.open_gate(2);
    let (status, _, p) = fx
        .send("POST", "/v1/outbox/held/1/release", "ui", None, None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(p["code_num"], 2011);

    // Both open: only row 1 leaves the held list.
    fx.held
        .switch_on
        .lock()
        .unwrap()
        .insert(PartyId::new(1), true);
    let (status, _, v) = fx
        .send("POST", "/v1/outbox/held/1/release", "ui", None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v, json!({"id": 1, "state": "NEW"}));
    let (_, _, held) = fx.get("/v1/outbox/held").await;
    assert_eq!(held.as_array().unwrap().len(), 1);
    assert_eq!(held[0]["id"], 2);
    assert_eq!(fx.calls(), (3, 0));

    // Drop of row 2: one drop call and no send.
    let (status, _, v) = fx
        .send("POST", "/v1/outbox/held/2/drop", "ui", None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["id"], 2);
    assert_eq!(fx.calls(), (3, 1));
    assert_eq!(fx.held.sends.load(Ordering::SeqCst), 0);

    // Unknown id: 404 / 1003.
    for action in ["release", "drop"] {
        let (status, _, p) = fx
            .send(
                "POST",
                &format!("/v1/outbox/held/99/{action}"),
                "ui",
                None,
                None,
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{action}");
        assert_eq!(p["code_num"], 1003);
    }
}

#[tokio::test]
async fn release_without_idempotency_key_is_422_and_no_call() {
    let fx = Fx::closed_with_two_held(1);
    let req = Request::builder()
        .method("POST")
        .uri("/v1/outbox/held/1/release")
        .header("X-Source", "ui")
        .header("X-Gate-Key", GATE_KEY)
        .body(Body::empty())
        .unwrap();
    let (status, _, p) = fx.call(req).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(p["fields"][0]["path"], "Idempotency-Key");
    assert_eq!(fx.calls(), (0, 0));
}

#[tokio::test]
async fn unauthenticated_wa_call_refused() {
    let fx = Fx::closed_with_two_held(1);
    let open = json!({"confirm": true, "approval_text": "go"});
    let cases = [
        (
            "POST",
            "/v1/settings/outbound-gate/open",
            Some(open.clone()),
        ),
        ("POST", "/v1/settings/outbound-gate/close", None),
        ("POST", "/v1/outbox/held/1/release", None),
        ("POST", "/v1/outbox/held/1/drop", None),
        (
            "PATCH",
            "/v1/settings/products",
            Some(json!({"value": silver_gold()})),
        ),
        ("GET", "/v1/outbox/held", None),
    ];
    for (method, uri, body) in cases {
        for bearer in [None, Some("Bearer wrong"), Some("Bearer ")] {
            let mut b = Request::builder()
                .method(method)
                .uri(uri)
                .header("X-Source", "wa")
                .header("X-Actor", "919800000001")
                .header("Idempotency-Key", "k")
                .header("If-Match", "0")
                .header("content-type", "application/json");
            if let Some(v) = bearer {
                b = b.header("Authorization", v);
            }
            let body = body
                .as_ref()
                .map_or_else(Body::empty, |v| Body::from(v.to_string()));
            let (status, _, p) = fx.call(b.body(body).unwrap()).await;
            assert_eq!(
                status,
                StatusCode::UNAUTHORIZED,
                "{method} {uri} {bearer:?}"
            );
            assert_eq!(p["code_num"], 1005);
        }
    }
    // A UI request that presents a wrong bearer is refused too.
    let req = Request::builder()
        .method("POST")
        .uri("/v1/settings/outbound-gate/open")
        .header("X-Source", "ui")
        .header("Idempotency-Key", "k")
        .header("Authorization", "Bearer wrong")
        .body(Body::from(open.to_string()))
        .unwrap();
    assert_eq!(fx.call(req).await.0, StatusCode::UNAUTHORIZED);
    assert!(fx.settings.sets().is_empty(), "no settings write");
    assert_eq!(fx.calls(), (0, 0), "no held call");
    assert_eq!(fx.held.lists.load(Ordering::SeqCst), 0);

    // With the right bearer a wa close goes through.
    let req = Request::builder()
        .method("POST")
        .uri("/v1/settings/outbound-gate/close")
        .header("X-Source", "wa")
        .header("X-Actor", "919800000001")
        .header("Idempotency-Key", "k")
        .header("Authorization", format!("Bearer {TOKEN}"))
        .header("X-Gate-Key", GATE_KEY)
        .body(Body::empty())
        .unwrap();
    assert_eq!(fx.call(req).await.0, StatusCode::OK);
}

/// The four gated routes: method, path, a body that succeeds, and the `If-Match` it needs.
fn gated() -> [(&'static str, &'static str, Option<Value>, Option<i32>); 4] {
    [
        (
            "POST",
            "/v1/settings/outbound-gate/open",
            Some(json!({"confirm": true, "approval_text": "go"})),
            None,
        ),
        ("POST", "/v1/settings/outbound-gate/close", None, None),
        (
            "PATCH",
            "/v1/settings/lks-allowlist",
            Some(json!({"value": ["120363@g.us"]})),
            Some(0),
        ),
        ("POST", "/v1/outbox/held/1/release", None, None),
    ]
}

/// A 403 problem with no code and no trace of the presented key.
fn assert_forbidden(case: &str, status: StatusCode, p: &Value) {
    assert_eq!(status, StatusCode::FORBIDDEN, "{case}");
    assert_eq!(p["status"], 403, "{case}");
    assert_eq!(p["title"], "FORBIDDEN", "{case}");
    assert!(p.get("code_num").is_none(), "{case}: no code_num");
    assert!(
        !p.to_string().contains("7f3a9"),
        "{case}: body echoes the key"
    );
}

#[tokio::test]
async fn gate_key_missing_or_wrong_key_is_403_with_no_write() {
    let wrong: [Option<&[u8]>; 7] = [
        None,
        Some(b"wrong"),
        Some(b"gate-key-7f3a9"),
        Some(b"gate-key-7f3a911"),
        Some(b"GATE-KEY-7F3A91"),
        Some(b""),
        Some(b"gate-key-7f3a9\xe9"),
    ];
    for (i, key) in wrong.iter().enumerate() {
        let fx = Fx::closed_with_two_held(1);
        fx.open_gate(2);
        for (method, uri, body, if_match) in gated() {
            let (status, _, p) = fx.send_key(method, uri, "ui", *key, if_match, body).await;
            assert_forbidden(&format!("{method} {uri} wrong key #{i}"), status, &p);
        }
        assert!(fx.settings.sets().is_empty(), "wrong key #{i}: no write");
        assert_eq!(fx.calls(), (0, 0), "wrong key #{i}: no held call");
    }
}

#[tokio::test]
async fn gate_key_right_key_gives_the_existing_answer() {
    let fx = Fx::closed_with_two_held(1);
    let [open, close, allow, release] = gated();
    let (status, _, v) = fx.send(open.0, open.1, "ui", open.3, open.2).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["state"], "OPEN");
    let (status, _, v) = fx.send(allow.0, allow.1, "ui", allow.3, allow.2).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["value"], json!(["120363@g.us"]));
    fx.held
        .switch_on
        .lock()
        .unwrap()
        .insert(PartyId::new(1), true);
    let (status, _, v) = fx
        .send(release.0, release.1, "ui", release.3, release.2)
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v, json!({"id": 1, "state": "NEW"}));
    let (status, _, v) = fx.send(close.0, close.1, "ui", close.3, close.2).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["state"], "CLOSED");
    // Release with the gate closed again: the existing 409 / 2011 from the seam.
    let (status, _, p) = fx
        .send("POST", "/v1/outbox/held/2/release", "ui", None, None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(p["code_num"], 2011);
    assert_eq!(fx.settings.sets().len(), 3);
    assert_eq!(fx.calls(), (2, 0));
}

#[tokio::test]
async fn gate_key_unset_key_refuses_every_gated_route() {
    for (name, key) in [
        ("unset", GateKey::unset()),
        ("empty", GateKey::new(String::new())),
        ("blank", GateKey::new(" \t".to_owned())),
    ] {
        let mut fx = Fx::closed_with_two_held(1);
        fx.open_gate(2);
        fx.gate_key = key;
        for (method, uri, body, if_match) in gated() {
            for presented in [Some(GATE_KEY.as_bytes()), Some(&b""[..]), None] {
                let (status, _, p) = fx
                    .send_key(method, uri, "ui", presented, if_match, body.clone())
                    .await;
                assert_forbidden(&format!("{method} {uri} {name}"), status, &p);
            }
        }
        assert!(fx.settings.sets().is_empty(), "{name}: no write");
        assert_eq!(fx.calls(), (0, 0), "{name}: no held call");
    }
}

#[tokio::test]
async fn gate_key_allowlist_takes_group_jids_only() {
    let fx = Fx::new();
    for jids in [
        json!(["919800000001@s.whatsapp.net"]),
        json!(["120363@g.us", "919800000001@s.whatsapp.net"]),
        json!(["@g.us"]),
        json!(["120363@g.us.evil"]),
        json!(["919800000001@s.whatsapp.net@g.us"]),
    ] {
        let (status, _, p) = fx
            .send(
                "PATCH",
                "/v1/settings/lks-allowlist",
                "ui",
                Some(0),
                Some(json!({"value": jids})),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{jids}");
        assert_eq!(p["code_num"], 1001, "{jids}");
        assert_eq!(p["fields"][0]["path"], "value", "{jids}");
        assert_eq!(p["fields"][0]["rule"], "group_jid", "{jids}");
    }
    assert!(fx.settings.sets().is_empty(), "no write");
    // Without the key the same body is 403: the key is checked before validation.
    let (status, _, p) = fx
        .send_key(
            "PATCH",
            "/v1/settings/lks-allowlist",
            "ui",
            None,
            Some(0),
            Some(json!({"value": ["919800000001@s.whatsapp.net"]})),
        )
        .await;
    assert_forbidden("user JID without key", status, &p);
    // An empty list stays valid.
    let (status, _, v) = fx
        .send(
            "PATCH",
            "/v1/settings/lks-allowlist",
            "ui",
            Some(0),
            Some(json!({"value": []})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(fx.settings.sets().len(), 1);
}

#[tokio::test]
async fn gate_key_check_order_and_ungated_routes() {
    let fx = Fx::closed_with_two_held(1);
    // 401 before 403: a wa call without a bearer never reaches the key check.
    let req = Request::builder()
        .method("POST")
        .uri("/v1/settings/outbound-gate/close")
        .header("X-Source", "wa")
        .header("X-Actor", "919800000001")
        .header("Idempotency-Key", "k")
        .body(Body::empty())
        .unwrap();
    let (status, _, p) = fx.call(req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(p["code_num"], 1005);
    // 2012 after the key; 403 without it.
    let no_text = Some(json!({"confirm": true}));
    let uri = "/v1/settings/outbound-gate/open";
    let (status, _, p) = fx.send("POST", uri, "ui", None, no_text.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(p["code_num"], 2012);
    let (status, _, p) = fx.send_key("POST", uri, "ui", None, None, no_text).await;
    assert_forbidden("open without key", status, &p);
    // Unknown id: 404 with the key, 403 without.
    let uri = "/v1/outbox/held/99/release";
    let (status, _, p) = fx.send("POST", uri, "ui", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(p["code_num"], 1003);
    let (status, _, p) = fx.send_key("POST", uri, "ui", None, None, None).await;
    assert_forbidden("release 99 without key", status, &p);
    assert!(fx.settings.sets().is_empty());
    // Not gated: drop, the GETs and the other settings PATCHes.
    let (status, _, v) = fx
        .send_key("POST", "/v1/outbox/held/2/drop", "ui", None, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    for uri in [
        "/v1/settings/outbound-gate",
        "/v1/settings/lks-allowlist",
        "/v1/outbox/held",
    ] {
        assert_eq!(fx.get(uri).await.0, StatusCode::OK, "{uri}");
    }
    let (status, _, v) = fx
        .send_key(
            "PATCH",
            "/v1/settings/payable-wording",
            "ui",
            None,
            Some(0),
            Some(json!({"value": "Payable"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (status, _, v) = fx
        .send_key(
            "PATCH",
            "/v1/settings/outbox.trading_day_end",
            "ui",
            None,
            Some(0),
            Some(json!({"value": "17:30"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
}
