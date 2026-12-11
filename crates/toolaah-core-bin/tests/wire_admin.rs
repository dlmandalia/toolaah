//! U2.07 `wire/admin.rs`: Recon (M19), Asks (M20), Settings (M04) and Sheet (M27) wired into the
//! state, and the unit-row routes `/v1/recon/eod`, `/v1/asks/{id}/answer`, `/v1/settings*`,
//! `/v1/vaults`, `/v1/issuers`, `/v1/templates` (04-lld/02-w2-wiring §1-2). Error map per
//! 04-lld/00-contracts-api §4: 1001 -> 422, 1003 -> 404, 1006 -> 428, 2001 -> 409.
//!
//! Tests marked `#[ignore = "D: ..."]` need a port impl or route that is not on this base; each is
//! listed in evidence/U2.07/defects.md.

mod common;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use toolaah_core_bin::app::Startup;
use toolaah_core_bin::state::{Deps, Mode, StateBuilder};
use toolaah_core_bin::wire;
use toolaah_ports::*;
use toolaah_types::Version;

/// In-memory versioned settings: `set` with a stale `expected` is 2001 and writes nothing.
#[derive(Default)]
struct VersionedSettings {
    rows: Mutex<HashMap<String, Setting>>,
    writes: Mutex<u32>,
}

impl VersionedSettings {
    fn with(key: &str, version: i32, value: &str) -> Arc<VersionedSettings> {
        let s = VersionedSettings::default();
        s.rows.lock().unwrap().insert(
            key.to_string(),
            Setting::new(key, Version::new(version), value),
        );
        Arc::new(s)
    }

    fn writes(&self) -> u32 {
        *self.writes.lock().unwrap()
    }
}

#[async_trait]
impl Settings for VersionedSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        self.rows
            .lock()
            .unwrap()
            .get(key)
            .cloned()
            .ok_or_else(|| Error::new(ErrorCode::NotFound, format!("no setting {key}")))
    }

    async fn set(
        &self,
        _ctx: &WriteCtx,
        key: &str,
        expected: Version,
        value: String,
    ) -> Result<Setting, Error> {
        let mut rows = self.rows.lock().unwrap();
        let Some(cur) = rows.get(key) else {
            return Err(Error::new(ErrorCode::NotFound, format!("no setting {key}")));
        };
        if cur.version != expected {
            return Err(Error::new(
                ErrorCode::VersionStale,
                "version is not current",
            ));
        }
        let next = Setting::new(key, Version::new(expected.get() + 1), value);
        rows.insert(key.to_string(), next.clone());
        *self.writes.lock().unwrap() += 1;
        Ok(next)
    }
}

/// A test-mode startup whose `Deps.settings` is `settings`; only `Read` is added (as a mock) after
/// the registry's wire files, so the `Settings` slot is whatever `wire/admin.rs` set.
fn admin_startup(settings: Arc<dyn Settings>) -> Startup {
    let mut deps = deps_ports();
    deps.settings = settings;
    Startup {
        mode: Mode::Test,
        clock: clock(),
        config: config(),
        connector: FakeConnector::ok(FakeMon::healthy()),
        deps: Some(deps),
        wire_extra: Some(Box::new(|b: &mut StateBuilder, _: &Deps| {
            b.set_read(Arc::new(MockRead::new()));
            b.mark_mock("Read");
        })),
    }
}

/// `Deps` over mocks with `settings` as the M04 snapshot.
fn deps_with(settings: Arc<dyn Settings>) -> Deps {
    let dp = deps_ports();
    Deps {
        db: Arc::new(MockDb::new()),
        clock: clock(),
        settings,
        outbox: dp.outbox,
        ledger: dp.ledger,
        pg: None,
        units: None,
    }
}

/// One HTTP response: status, head (status line and headers) and body.
struct Res {
    status: u16,
    head: String,
    body: String,
}

impl Res {
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_string())
        })
    }

    /// The problem body's `code_num`.
    fn code_num(&self) -> Option<u16> {
        let rest = self.body.split_once("\"code_num\":")?.1;
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    }
}

/// One HTTP/1.1 request over a fresh connection.
async fn send(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Res {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n");
    for (k, v) in headers {
        req += &format!("{k}: {v}\r\n");
    }
    if !body.is_empty() {
        req += "Content-Type: application/json\r\n";
    }
    req += &format!("Content-Length: {}\r\n\r\n{body}", body.len());
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    Res {
        status,
        head: head.to_string(),
        body: body.to_string(),
    }
}

/// Write headers every unit-row POST/PATCH carries (core-v1.yaml parameters).
fn write_headers<'a>(key: &'a str, actor: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        ("Idempotency-Key", key),
        ("X-Source", "ui"),
        ("X-Actor", actor),
    ]
}

const KEY: &str = "trade.cutoff";

/// `/v1/settings/{key}`: 200 + ETag, PATCH with the current `If-Match`, 404/1003, 422/1001,
/// 428/1006 without `If-Match`, 409/2001 with a stale one and 0 writes.
async fn check_settings_routes(addr: SocketAddr, settings: &VersionedSettings) {
    let path = format!("/v1/settings/{KEY}");
    let res = send(addr, "GET", &path, &[], "").await;
    assert_eq!(res.status, 200, "GET known key: {}", res.body);
    assert_eq!(res.header("etag").as_deref(), Some("3"));
    assert!(res.body.contains("\"version\":3"), "{}", res.body);

    let mut h = write_headers("k-1", "ui");
    h.push(("If-Match", "3"));
    let res = send(addr, "PATCH", &path, &h, r#"{"value":"16:00"}"#).await;
    assert_eq!(res.status, 200, "PATCH current If-Match: {}", res.body);
    assert_eq!(res.header("etag").as_deref(), Some("4"));
    assert_eq!(settings.writes(), 1);

    let res = send(addr, "GET", "/v1/settings/no.such.key", &[], "").await;
    assert_eq!(
        (res.status, res.code_num()),
        (404, Some(1003)),
        "{}",
        res.body
    );

    let mut h = write_headers("k-2", "ui");
    h.push(("If-Match", "4"));
    let res = send(addr, "PATCH", &path, &h, r#"{"nope":1}"#).await;
    assert_eq!(
        (res.status, res.code_num()),
        (422, Some(1001)),
        "{}",
        res.body
    );

    // Missing If-Match: 428 / 1006, nothing written.
    let h = write_headers("k-3", "ui");
    let res = send(addr, "PATCH", &path, &h, r#"{"value":"17:00"}"#).await;
    assert_eq!(
        (res.status, res.code_num()),
        (428, Some(1006)),
        "{}",
        res.body
    );
    assert_eq!(settings.writes(), 1, "no write without If-Match");

    // Stale If-Match: 409 / 2001, 0 writes, the stored value unchanged.
    let mut h = write_headers("k-4", "ui");
    h.push(("If-Match", "3"));
    let res = send(addr, "PATCH", &path, &h, r#"{"value":"17:00"}"#).await;
    assert_eq!(
        (res.status, res.code_num()),
        (409, Some(2001)),
        "{}",
        res.body
    );
    assert_eq!(settings.writes(), 1, "stale If-Match writes nothing");
    let res = send(addr, "GET", &path, &[], "").await;
    assert_eq!(res.header("etag").as_deref(), Some("4"));
    assert!(res.body.contains("16:00"), "{}", res.body);
}

/// The Settings part of `wire_admin`: wired from `Deps.settings` and served on `/v1/settings/{key}`.
#[tokio::test]
async fn wire_admin_settings() {
    let settings = VersionedSettings::with(KEY, 3, "\"15:30\"");
    let app = spawn_app(admin_startup(settings.clone())).await;
    check_settings_routes(app.addr, &settings).await;
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

/// `wire/admin.rs` alone: Settings is the `Deps` M04 impl; other units' ports stay unset.
#[test]
fn wire_admin_sets_settings_from_deps() {
    let settings: Arc<dyn Settings> = VersionedSettings::with(KEY, 1, "1");
    let deps = deps_with(settings.clone());
    let mut b = StateBuilder::new(
        clock(),
        Arc::new(MockDb::new()),
        Arc::new(FakeMon::healthy()),
    );
    wire::admin::wire(&mut b, &deps);
    let state = b.build(Mode::Test).unwrap();
    let wired = state.ports.settings.clone().expect("Settings is wired");
    assert!(Arc::ptr_eq(&wired, &settings), "Settings is Deps.settings");
    assert!(
        state.ports.vault_delivery.is_none(),
        "VaultDelivery is U2.06's"
    );
    assert!(
        state.ports.template_store.is_none(),
        "TemplateStore is U2.06's"
    );
}

#[tokio::test]
#[ignore = "D: Recon, Asks impl missing and vaults/issuers/templates/recon/asks routes not mounted, see evidence/U2.07/defects.md"]
async fn wire_admin() {
    let settings = VersionedSettings::with(KEY, 3, "\"15:30\"");
    let app = spawn_app(admin_startup(settings.clone())).await;
    let addr = app.addr;
    check_settings_routes(addr, &settings).await;

    let res = send(
        addr,
        "POST",
        "/v1/recon/eod",
        &write_headers("r-1", "ui"),
        r#"{"rows":[]}"#,
    )
    .await;
    assert!(matches!(res.status, 200 | 202), "recon eod: {}", res.body);
    let res = send(
        addr,
        "POST",
        "/v1/recon/eod",
        &write_headers("r-2", "ui"),
        "not json",
    )
    .await;
    assert_eq!(
        (res.status, res.code_num()),
        (422, Some(1001)),
        "{}",
        res.body
    );

    let res = send(
        addr,
        "POST",
        "/v1/asks/1/answer",
        &write_headers("a-1", "ui"),
        r#"{"answer":{"yes":true}}"#,
    )
    .await;
    assert_eq!(res.status, 200, "answer open ask: {}", res.body);
    let res = send(
        addr,
        "POST",
        "/v1/asks/999999/answer",
        &write_headers("a-2", "ui"),
        r#"{"answer":{"yes":true}}"#,
    )
    .await;
    assert_eq!(
        (res.status, res.code_num()),
        (404, Some(1003)),
        "{}",
        res.body
    );

    for (path, body) in [
        ("/v1/vaults", r#"{"name":"Vault B","active":true}"#),
        ("/v1/issuers", r#"{"name":"Issuer B"}"#),
        ("/v1/templates", r#"{"kind":"invoice","name":"T-B"}"#),
    ] {
        let res = send(addr, "GET", path, &[], "").await;
        assert_eq!(res.status, 200, "GET {path}: {}", res.body);
        let res = send(addr, "POST", path, &write_headers(path, "ui"), body).await;
        assert_eq!(res.status, 201, "POST {path}: {}", res.body);
    }
    app.stop();
}

/// AT-FR-28-a (GC-06): one missing, one extra, one altered and one value diff over Rs 1 give 4
/// flags; a diff of exactly Rs 1 gives no value flag.
#[tokio::test]
#[ignore = "D: Recon impl missing, see evidence/U2.07/defects.md"]
async fn at_fr_28_a() {
    let app = spawn_app(admin_startup(VersionedSettings::with(KEY, 1, "1"))).await;
    let flags = |body: &str| -> Vec<String> {
        body.split("\"kind\":\"")
            .skip(1)
            .filter_map(|rest| rest.split_once('"').map(|(k, _)| k.to_string()))
            .collect()
    };
    let gc06 = r#"{"day":"2027-01-15","rows":[
        {"kind":"invoice","number":"INV-2","party":"P2","total":"1000.00"},
        {"kind":"invoice","number":"INV-3","party":"P3-altered","total":"500.00"},
        {"kind":"invoice","number":"INV-4","party":"P4","total":"201.01"},
        {"kind":"invoice","number":"INV-9","party":"P9","total":"10.00"}]}"#;
    let res = send(
        app.addr,
        "POST",
        "/v1/recon/eod",
        &write_headers("eod-1", "ui"),
        gc06,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.body);
    let mut kinds = flags(&res.body);
    kinds.sort();
    assert_eq!(kinds, ["altered", "extra", "missing", "value_diff"]);

    let exact = gc06.replace("201.01", "201.00");
    let res = send(
        app.addr,
        "POST",
        "/v1/recon/eod",
        &write_headers("eod-2", "ui"),
        &exact,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.body);
    assert!(
        !flags(&res.body).iter().any(|k| k == "value_diff"),
        "Rs 1 is no value flag"
    );
    app.stop();
}

/// AT-FR-5-a: a member who did not open the ask answers it; the answer is accepted and the
/// answering sender is the audited `answered_by`; nothing was written for the ask before it.
#[tokio::test]
#[ignore = "D: Asks impl missing, see evidence/U2.07/defects.md"]
async fn at_fr_5_a() {
    let app = spawn_app(admin_startup(VersionedSettings::with(KEY, 1, "1"))).await;
    let asks = app.state.ports.asks.clone().expect("Asks is wired");
    let ask = asks
        .open(AskOpen::new(
            AskKind::Alias,
            "group@g.us",
            r#"{"text":"Who is RJ?","by":"+919800000001"}"#,
        ))
        .await
        .unwrap();
    let events = send(
        app.addr,
        "GET",
        &format!("/v1/events?ask_id={}", ask.id.get()),
        &[],
        "",
    )
    .await;
    assert_eq!(
        events.body.matches("\"seq\"").count(),
        0,
        "0 domain writes before the answer"
    );

    let h = write_headers("ans-1", "+919800000002");
    let res = send(
        app.addr,
        "POST",
        &format!("/v1/asks/{}/answer", ask.id.get()),
        &h,
        r#"{"answer":{"party":"Raj Jewels"}}"#,
    )
    .await;
    assert_eq!(res.status, 200, "non-initiator answer: {}", res.body);
    let events = send(
        app.addr,
        "GET",
        &format!("/v1/events?ask_id={}", ask.id.get()),
        &[],
        "",
    )
    .await;
    assert!(
        events.body.contains("+919800000002"),
        "answered_by audited: {}",
        events.body
    );
    app.stop();
}

/// AT-FR-96-a: a unit-change ask answered yes leaves a versioned event with old/new unit, who
/// and when.
#[tokio::test]
#[ignore = "D: Asks impl missing, see evidence/U2.07/defects.md"]
async fn at_fr_96_a() {
    let app = spawn_app(admin_startup(VersionedSettings::with(KEY, 1, "1"))).await;
    let asks = app.state.ports.asks.clone().expect("Asks is wired");
    let ask = asks
        .open(AskOpen::new(
            AskKind::Unit,
            "group@g.us",
            r#"{"party":"P1","old_unit":"kg","new_unit":"g","by":"+919800000001"}"#,
        ))
        .await
        .unwrap();
    let h = write_headers("unit-1", "+919800000002");
    let res = send(
        app.addr,
        "POST",
        &format!("/v1/asks/{}/answer", ask.id.get()),
        &h,
        r#"{"answer":{"yes":true}}"#,
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.body);
    let events = send(
        app.addr,
        "GET",
        &format!("/v1/events?ask_id={}", ask.id.get()),
        &[],
        "",
    )
    .await;
    for want in [
        "\"old_unit\":\"kg\"",
        "\"new_unit\":\"g\"",
        "+919800000002",
        "\"at\"",
    ] {
        assert!(events.body.contains(want), "{want} in {}", events.body);
    }
    app.stop();
}

/// AT-FR-122-a: a second vault with its own template and delivery method; the list shows both,
/// each with its own template and method at its current version.
#[tokio::test]
#[ignore = "D: vaults impl and /v1/vaults route missing, see evidence/U2.07/defects.md"]
async fn at_fr_122_a() {
    let app = spawn_app(admin_startup(VersionedSettings::with(KEY, 1, "1"))).await;
    let res = send(
        app.addr,
        "POST",
        "/v1/vaults",
        &write_headers("v-2", "ui"),
        r#"{"name":"Vault B","active":true,"template":"T-B","method":"email"}"#,
    )
    .await;
    assert_eq!(res.status, 201, "{}", res.body);
    let res = send(app.addr, "GET", "/v1/vaults", &[], "").await;
    assert_eq!(res.status, 200, "{}", res.body);
    assert_eq!(
        res.body.matches("\"version\":").count(),
        2,
        "both vaults: {}",
        res.body
    );
    let b = res
        .body
        .split('{')
        .find(|v| v.contains("\"name\":\"Vault B\""))
        .unwrap_or_default();
    assert!(
        b.contains("\"template\":\"T-B\"") && b.contains("\"method\":\"email\""),
        "{b}"
    );
    app.stop();
}

/// `wire_all` in test mode sets Recon, Asks, Settings and Sheet; one request per route is not 5xx.
#[tokio::test]
#[ignore = "D: Recon, Asks, Sheet impl missing, see evidence/U2.07/defects.md"]
async fn wire_recon_asks_settings_vaults_smoke() {
    let settings = VersionedSettings::with(KEY, 1, "1");
    let app = spawn_app(admin_startup(settings)).await;
    let p = &app.state.ports;
    assert!(p.recon.is_some() && p.asks.is_some() && p.settings.is_some() && p.sheet.is_some());
    for (method, path, body) in [
        ("POST", "/v1/recon/eod", r#"{"rows":[]}"#),
        ("POST", "/v1/asks/1/answer", r#"{"answer":{"yes":true}}"#),
        ("GET", "/v1/settings/trade.cutoff", ""),
        ("GET", "/v1/vaults", ""),
        ("GET", "/v1/issuers", ""),
        ("GET", "/v1/templates", ""),
    ] {
        let res = send(app.addr, method, path, &write_headers(path, "ui"), body).await;
        assert!(
            res.status < 500,
            "{method} {path}: {} {}",
            res.status,
            res.body
        );
    }
    app.stop();
}
