//! CR-093 source trust (ADR-029 S-02) through `router::router`: one test per mounted route family
//! for the `X-Source: wa` bearer rule at the edge, plus the raw gate-settings write block. Every
//! test name has `source_trust`.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as the
// other toolaah-api test targets.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, header};
use axum::response::Response;
use serde_json::Value;
use toolaah_api::edge::{AppState, SourceAuth, with_source_auth};
use toolaah_api::router::router;
use toolaah_api::routes::wa::BridgeAuth;
use toolaah_ports::{
    Clock, Error, IstDate, MockDb, Mono, Page, PageReq, Read, Setting, Settings, UtcTime, WriteCtx,
};
use toolaah_types::Version;

/// The bridge token both verifiers accept. Never printed by an assertion.
const TOKEN: &str = "bridge-secret";
const BEARER: &str = "Bearer bridge-secret";

/// Clock whose deadlines never fire.
struct StillClock;

impl Clock for StillClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(0)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::pending())
    }
}

/// Port call counters; clones share them.
#[derive(Clone, Default)]
struct Calls {
    reads: Arc<AtomicUsize>,
    sets: Arc<AtomicUsize>,
}

impl Calls {
    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }

    fn sets(&self) -> usize {
        self.sets.load(Ordering::SeqCst)
    }
}

/// `Read` answering an empty page and counting every call.
struct CountRead(Calls);

#[async_trait]
impl Read for CountRead {
    async fn dashboard(&self, _page: PageReq) -> Result<Page, Error> {
        self.0.reads.fetch_add(1, Ordering::SeqCst);
        Ok(Page::default())
    }
    async fn status(&self, _page: PageReq) -> Result<Page, Error> {
        self.0.reads.fetch_add(1, Ordering::SeqCst);
        Ok(Page::default())
    }
    async fn pending(&self, _page: PageReq) -> Result<Page, Error> {
        self.0.reads.fetch_add(1, Ordering::SeqCst);
        Ok(Page::default())
    }
    async fn events(
        &self,
        _object_type: Option<String>,
        _object_id: Option<i64>,
        _page: PageReq,
    ) -> Result<Page, Error> {
        self.0.reads.fetch_add(1, Ordering::SeqCst);
        Ok(Page::default())
    }
}

/// `Settings` with every key at version 3; `set` bumps to 4 and is counted, as is `get`.
struct CountSettings(Calls);

#[async_trait]
impl Settings for CountSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        self.0.reads.fetch_add(1, Ordering::SeqCst);
        Ok(Setting::new(key, Version::new(3), "\"dark\""))
    }
    async fn set(
        &self,
        _ctx: &WriteCtx,
        key: &str,
        _expected: Version,
        value: String,
    ) -> Result<Setting, Error> {
        self.0.sets.fetch_add(1, Ordering::SeqCst);
        Ok(Setting::new(key, Version::new(4), value))
    }
}

/// Route-level bearer check (`/wa/*`, `/asks/*`).
struct Bridge;

impl BridgeAuth for Bridge {
    fn verify(&self, token: &str) -> bool {
        token == TOKEN
    }
}

/// Edge verifier, as core-bin backs it with its `BridgeAuth`.
struct Source;

impl SourceAuth for Source {
    fn verify(&self, token: &str) -> bool {
        token == TOKEN
    }
}

/// Read and settings count their calls, `bridge_auth` is set, every other slot is unset (503).
fn state(calls: &Calls) -> AppState {
    AppState::new(
        Arc::new(CountRead(calls.clone())),
        Arc::new(CountSettings(calls.clone())),
        Arc::new(MockDb::new()),
        Arc::new(StillClock),
    )
    .with_bridge_auth(Arc::new(Bridge))
}

/// The app with the verifier injected, and the same app without it.
fn apps(calls: &Calls) -> (Router, Router) {
    (
        with_source_auth(router(state(calls)), Arc::new(Source)),
        router(state(calls)),
    )
}

/// One route of a family: method, path, body, and the status a `ui` request gets today.
struct Family {
    method: &'static str,
    uri: &'static str,
    body: &'static str,
    status: u16,
}

impl Family {
    fn request(&self, source: Option<&str>, auth: Option<&str>) -> Request<Body> {
        let mut b = Request::builder()
            .method(self.method)
            .uri(self.uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header("idempotency-key", "k-1")
            .header("if-match", "3")
            .header("x-actor", "+919800000001");
        if let Some(s) = source {
            b = b.header("x-source", s);
        }
        if let Some(a) = auth {
            b = b.header(header::AUTHORIZATION, a);
        }
        b.body(Body::from(self.body)).unwrap()
    }
}

async fn send(app: &Router, req: Request<Body>) -> Response {
    tower::ServiceExt::oneshot(app.clone(), req)
        .await
        .expect("infallible")
}

async fn body_json(res: Response) -> Value {
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

/// 401 `UNAUTHORIZED` 1005 problem+json.
async fn assert_unauthorized(case: &str, res: Response) {
    assert_eq!(res.status().as_u16(), 401, "{case}: status");
    assert_eq!(
        res.headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/problem+json"),
        "{case}: content-type"
    );
    let body = body_json(res).await;
    assert_eq!(body["code_num"], 1005, "{case}: code_num in {body}");
    assert_eq!(body["code"], "UNAUTHORIZED", "{case}: code in {body}");
}

/// The four Requirement 19 cases, plus a wrong bearer, for one family.
async fn check(name: &str, f: Family) {
    // `X-Source: wa` without a bearer: 401 / 1005, no port call.
    let calls = Calls::default();
    let (trusted, _) = apps(&calls);
    let res = send(&trusted, f.request(Some("wa"), None)).await;
    assert_unauthorized(&format!("{name} wa without bearer"), res).await;
    let res = send(&trusted, f.request(Some("wa"), Some("Bearer wrong"))).await;
    assert_unauthorized(&format!("{name} wa wrong bearer"), res).await;
    assert_eq!(calls.reads() + calls.sets(), 0, "{name}: port calls");

    // A valid bearer reaches the route's own answer, the same as `ui` gets.
    let res = send(&trusted, f.request(Some("wa"), Some(BEARER))).await;
    assert_eq!(res.status().as_u16(), f.status, "{name} wa valid bearer");
    let wa_body = body_json(res).await;
    assert_ne!(wa_body["code_num"], 1005, "{name} wa valid bearer");

    // `ui` gets the same status with or without the verifier injected.
    let calls = Calls::default();
    let (trusted, plain) = apps(&calls);
    let with = send(&trusted, f.request(Some("ui"), None)).await;
    let without = send(&plain, f.request(Some("ui"), None)).await;
    assert_eq!(with.status().as_u16(), f.status, "{name} ui with verifier");
    assert_eq!(without.status().as_u16(), f.status, "{name} ui without");

    // No verifier injected: `wa` fails closed even with a valid-looking bearer.
    let calls = Calls::default();
    let (_, plain) = apps(&calls);
    let res = send(&plain, f.request(Some("wa"), Some(BEARER))).await;
    assert_unauthorized(&format!("{name} wa no verifier"), res).await;
    assert_eq!(calls.reads() + calls.sets(), 0, "{name}: port calls");
}

#[tokio::test]
async fn source_trust_read() {
    let f = Family {
        method: "GET",
        uri: "/v1/dashboard",
        body: "",
        status: 200,
    };
    check("read", f).await;
}

#[tokio::test]
async fn source_trust_settings() {
    let f = Family {
        method: "PATCH",
        uri: "/v1/settings/ui.theme",
        body: r#"{"value":"dark"}"#,
        status: 200,
    };
    check("settings", f).await;
}

#[tokio::test]
async fn source_trust_trades() {
    let f = Family {
        method: "POST",
        uri: "/v1/trades",
        body: "{}",
        status: 503,
    };
    check("trades", f).await;
}

#[tokio::test]
async fn source_trust_parties() {
    let f = Family {
        method: "POST",
        uri: "/v1/parties",
        body: "{}",
        status: 503,
    };
    check("parties", f).await;
}

#[tokio::test]
async fn source_trust_stock() {
    let f = Family {
        method: "POST",
        uri: "/v1/receipts",
        body: "{}",
        status: 503,
    };
    check("stock", f).await;
}

#[tokio::test]
async fn source_trust_alloc() {
    let f = Family {
        method: "POST",
        uri: "/v1/allotments/run",
        body: "{}",
        status: 503,
    };
    check("alloc", f).await;
}

#[tokio::test]
async fn source_trust_delivery() {
    let f = Family {
        method: "POST",
        uri: "/v1/deliveries",
        body: "{}",
        status: 503,
    };
    check("delivery", f).await;
}

#[tokio::test]
async fn source_trust_do() {
    let f = Family {
        method: "POST",
        uri: "/v1/dos/41/approve",
        body: "",
        status: 503,
    };
    check("do", f).await;
}

#[tokio::test]
async fn source_trust_docs() {
    let f = Family {
        method: "GET",
        uri: "/v1/docs/7/v/1/file",
        body: "",
        status: 503,
    };
    check("docs", f).await;
}

/// `/wa/*` keeps its own bearer check; with a valid bearer the unwired route answers 503.
#[tokio::test]
async fn source_trust_wa() {
    let f = Family {
        method: "GET",
        uri: "/v1/wa/outbox",
        body: "",
        status: 401,
    };
    // A `ui` call without a bearer still meets the route's own 401; only the wa cases differ.
    let calls = Calls::default();
    let (trusted, plain) = apps(&calls);
    let res = send(&trusted, f.request(Some("wa"), None)).await;
    assert_unauthorized("wa wa without bearer", res).await;
    let res = send(&trusted, f.request(Some("wa"), Some("Bearer wrong"))).await;
    assert_unauthorized("wa wa wrong bearer", res).await;
    let res = send(&trusted, f.request(Some("wa"), Some(BEARER))).await;
    assert_eq!(res.status().as_u16(), 503, "wa wa valid bearer");
    for app in [&trusted, &plain] {
        let res = send(app, f.request(Some("ui"), Some(BEARER))).await;
        assert_eq!(res.status().as_u16(), 503, "wa ui with bearer");
        let res = send(app, f.request(Some("ui"), None)).await;
        assert_eq!(res.status().as_u16(), f.status, "wa ui without bearer");
    }
    let res = send(&plain, f.request(Some("wa"), Some(BEARER))).await;
    assert_unauthorized("wa wa no verifier", res).await;
    assert_eq!(calls.reads() + calls.sets(), 0, "wa: port calls");
}

/// `/asks/*` with `bridge_auth` set and `asks` unset answers 503 to every route-level caller.
#[tokio::test]
async fn source_trust_asks() {
    let f = Family {
        method: "POST",
        uri: "/v1/asks/7/answer",
        body: "{}",
        status: 503,
    };
    check("asks", f).await;
}

#[tokio::test]
async fn source_trust_no_source_header_passes_untouched() {
    let calls = Calls::default();
    let (trusted, plain) = apps(&calls);
    let f = Family {
        method: "GET",
        uri: "/v1/dashboard",
        body: "",
        status: 200,
    };
    for app in [&trusted, &plain] {
        let res = send(app, f.request(None, None)).await;
        assert_eq!(res.status().as_u16(), 200, "no X-Source");
        let res = send(app, f.request(Some("WA"), None)).await;
        assert_eq!(res.status().as_u16(), 200, "X-Source: WA is not wa");
    }
    assert_eq!(calls.reads(), 4);
}

#[tokio::test]
async fn source_trust_health_routes_stay_outside_the_edge() {
    let calls = Calls::default();
    let (_, plain) = apps(&calls);
    let req = Request::get("/v1/healthz")
        .header("x-source", "wa")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&plain, req).await.status().as_u16(), 200, "healthz");
}

#[tokio::test]
async fn source_trust_raw_gate_settings_writes_are_403() {
    for uri in [
        "/v1/settings/outbound_gate",
        "/v1/settings/lks_jid_allowlist",
        "/v1/settings/lks%5Fjid%5Fallowlist",
    ] {
        for (source, auth) in [("ui", None), ("wa", Some(BEARER))] {
            for method in ["PATCH", "PUT", "POST", "DELETE"] {
                let calls = Calls::default();
                let (trusted, _) = apps(&calls);
                let f = Family {
                    method,
                    uri,
                    body: r#"{"value":"OPEN"}"#,
                    status: 403,
                };
                let res = send(&trusted, f.request(Some(source), auth)).await;
                let case = format!("{method} {uri} {source}");
                assert_eq!(res.status().as_u16(), 403, "{case}: status");
                assert_eq!(
                    res.headers()
                        .get(header::CONTENT_TYPE)
                        .and_then(|v| v.to_str().ok()),
                    Some("application/problem+json"),
                    "{case}: content-type"
                );
                let body = body_json(res).await;
                assert_eq!(body["status"], 403, "{case}: body {body}");
                assert_eq!(body["title"], "FORBIDDEN", "{case}: body {body}");
                assert!(body.get("code").is_none(), "{case}: body {body}");
                assert!(body.get("code_num").is_none(), "{case}: body {body}");
                assert_eq!(calls.sets(), 0, "{case}: set calls");
            }
        }
    }
}

#[tokio::test]
async fn source_trust_other_settings_keys_and_gate_reads_unchanged() {
    let calls = Calls::default();
    let (trusted, _) = apps(&calls);
    let f = Family {
        method: "PATCH",
        uri: "/v1/settings/ui.theme",
        body: r#"{"value":"dark"}"#,
        status: 200,
    };
    let res = send(&trusted, f.request(Some("ui"), None)).await;
    assert_eq!(res.status().as_u16(), 200, "PATCH ui.theme");
    assert_eq!(calls.sets(), 1, "ui.theme set calls");
    let f = Family {
        method: "GET",
        uri: "/v1/settings/outbound_gate",
        body: "",
        status: 200,
    };
    let res = send(&trusted, f.request(Some("ui"), None)).await;
    assert_eq!(res.status().as_u16(), 200, "GET outbound_gate");
    assert_eq!(calls.sets(), 1, "no set on GET");
}
