//! Test doubles for the router tests: a clock that never fires, fakes for the four api-local seams,
//! success mocks for every port a mounted router calls, the 27 routes with a valid request each,
//! and helpers that drive `router::router` in process with `oneshot`.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, header};
use axum::response::Response;
use serde_json::Value;
use tokio::sync::mpsc;
use toolaah_api::edge::{AppState, SourceAuth, with_source_auth};
use toolaah_api::routes::trades::{TradeEvent, TradeEvents, TradeReader};
use toolaah_api::routes::wa::{BridgeAuth, WaOutboxSource};
use toolaah_ports::{
    Bar, Clock, DocRef, Error, ImpactPreview, InboundAck, IstDate, MockAllocService, MockAsks,
    MockDb, MockDeliveryService, MockDoService, MockDocStore, MockPartyService, MockRead,
    MockSettings, MockStockService, MockTradeService, MockWaFlow, Mono, Party, PartyCreate, Plan,
    PricingType, ReallotState, Side, Trade, TradeCreate, UnitQty, UtcTime, WaAck, WaOutboxPage,
};
use toolaah_types::{
    BarId, CommodityId, DocId, LegalEntityId, OutboxId, PartyId, Qty, ReceiptId, TradeId, Version,
};

/// The bridge token `FakeAuth` accepts.
pub const TOKEN: &str = "bridge-secret";

/// Clock whose deadlines never fire, so no request is cut short by the edge.
pub struct StillClock;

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

/// Seam call counter; clones share it.
#[derive(Clone, Default)]
pub struct Calls(Arc<AtomicUsize>);

impl Calls {
    fn hit(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    pub fn count(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

/// `TradeReader` fake: counts reads and answers with `trade()`.
pub struct FakeReader(pub Calls);

impl TradeReader for FakeReader {
    fn get(&self, _id: TradeId) -> Pin<Box<dyn Future<Output = Result<Trade, Error>> + Send + '_>> {
        self.0.hit();
        Box::pin(async { Ok(trade()) })
    }
}

/// `TradeEvents` fake: counts subscribes and keeps every stream open until it drops.
pub struct FakeEvents {
    pub calls: Calls,
    held: Mutex<Vec<mpsc::Sender<TradeEvent>>>,
}

impl FakeEvents {
    pub fn new(calls: Calls) -> FakeEvents {
        FakeEvents {
            calls,
            held: Mutex::new(Vec::new()),
        }
    }
}

impl TradeEvents for FakeEvents {
    fn subscribe(
        &self,
        _id: TradeId,
        _after_seq: Option<i64>,
    ) -> Result<mpsc::Receiver<TradeEvent>, Error> {
        self.calls.hit();
        let (tx, rx) = mpsc::channel(1);
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(tx);
        Ok(rx)
    }
}

/// `WaOutboxSource` fake: counts calls; an empty page and a plain ack.
pub struct FakeOutbox(pub Calls);

impl WaOutboxSource for FakeOutbox {
    fn outbox(
        &self,
        _cursor: Option<String>,
        _wait_ms: u32,
    ) -> Pin<Box<dyn Future<Output = Result<WaOutboxPage, Error>> + Send + '_>> {
        self.0.hit();
        Box::pin(async { Ok(WaOutboxPage::default()) })
    }

    fn ack(
        &self,
        _id: OutboxId,
        _ack: WaAck,
    ) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + '_>> {
        self.0.hit();
        Box::pin(async { Ok(()) })
    }
}

/// Bearer check that accepts `TOKEN` only.
pub struct FakeAuth;

impl BridgeAuth for FakeAuth {
    fn verify(&self, token: &str) -> bool {
        token == TOKEN
    }
}

/// Edge source-trust check (CR-093) that accepts `TOKEN` only.
pub struct FakeSource;

impl SourceAuth for FakeSource {
    fn verify(&self, token: &str) -> bool {
        token == TOKEN
    }
}

/// `router::router` over `state` with `FakeSource` injected, as core-bin injects its verifier.
pub fn trusted(state: AppState) -> Router {
    with_source_auth(toolaah_api::router::router(state), Arc::new(FakeSource))
}

/// `AppState::new` with no slot set; the read, settings and db mocks fail on any call.
pub fn bare() -> AppState {
    AppState::new(
        Arc::new(MockRead::new()),
        Arc::new(MockSettings::new()),
        Arc::new(MockDb::new()),
        Arc::new(StillClock),
    )
}

/// Every slot a mounted router needs, each answering success; `Calls` counts the seam calls.
pub fn full() -> (AppState, Calls) {
    let calls = Calls::default();
    let state = bare()
        .with_trade_service(Arc::new(trade_service()))
        .with_trade_reader(Arc::new(FakeReader(calls.clone())))
        .with_trade_events(Arc::new(FakeEvents::new(calls.clone())))
        .with_party_service(Arc::new(party_service()))
        .with_stock_service(Arc::new(stock_service()))
        .with_alloc_service(Arc::new(alloc_service()))
        .with_delivery_service(Arc::new(delivery_service()))
        .with_do_service(Arc::new(do_service()))
        .with_doc_store(Arc::new(doc_store()))
        .with_wa_flow(Arc::new(wa_flow()))
        .with_wa_outbox(Arc::new(FakeOutbox(calls.clone())))
        .with_bridge_auth(Arc::new(FakeAuth))
        .with_asks(Arc::new(asks()));
    (state, calls)
}

/// Trade 101 at version 2.
pub fn trade() -> Trade {
    let body = TradeCreate::new(
        Side::Buy,
        PricingType::FixedMcx,
        "standard",
        PartyId::new(7),
        CommodityId::new(1),
        UnitQty::new(Qty::from_e4(300_000), "kg"),
    );
    Trade::new(
        TradeId::new(101),
        "T-0101",
        Version::new(2),
        ReallotState::Done,
        body,
    )
}

fn party() -> Party {
    let body = PartyCreate::new("JJPL", "JJ Precious Ltd", LegalEntityId::new(12));
    Party::new(PartyId::new(7), Version::new(4), body)
}

fn doc_ref() -> DocRef {
    DocRef::new(DocId::new(41), Version::new(1))
}

fn trade_service() -> MockTradeService {
    let mut m = MockTradeService::new();
    m.expect_create().returning(|_, _| Ok(trade()));
    m.expect_edit().returning(|_, _, _, _| Ok(trade()));
    m.expect_fix().returning(|_, _, _, _| Ok(trade()));
    m.expect_cancel().returning(|_, _, _| Ok(trade()));
    m.expect_side_fix().returning(|_, _, _, _| Ok(trade()));
    m
}

fn party_service() -> MockPartyService {
    let mut m = MockPartyService::new();
    m.expect_create().returning(|_, _| Ok(party()));
    m.expect_edit().returning(|_, _, _, _| Ok(party()));
    m.expect_add_alias().returning(|_, _, _, _| Ok(party()));
    m.expect_add_number().returning(|_, _, _, _| Ok(party()));
    m.expect_add_gst_co().returning(|_, _, _, _| Ok(party()));
    m
}

fn stock_service() -> MockStockService {
    let mut m = MockStockService::new();
    m.expect_receipt()
        .returning(|_, _, _| Ok(ReceiptId::new(55)));
    m.expect_dup_bar().returning(|_, _, _| Ok(()));
    m.expect_patch_bar().returning(|_, _, _, _| {
        Ok(Bar::new(
            BarId::new(9001),
            "S-000123",
            UnitQty::new(Qty::from_e4(300_010), "kg"),
            Version::new(2),
        ))
    });
    m
}

fn alloc_service() -> MockAllocService {
    let mut m = MockAllocService::new();
    m.expect_commit().returning(|_, _| Ok(Plan::default()));
    m.expect_path_b().returning(|_, _| Ok(Plan::default()));
    m.expect_impact()
        .returning(|id, _| Ok(ImpactPreview::new(id, Plan::default(), Plan::default())));
    m
}

fn delivery_service() -> MockDeliveryService {
    let mut m = MockDeliveryService::new();
    m.expect_handover().returning(|_, _, _| Ok(()));
    m
}

fn do_service() -> MockDoService {
    let mut m = MockDoService::new();
    m.expect_checks().returning(|_| Ok(None));
    m.expect_pack().returning(|_, _| Ok(doc_ref()));
    m.expect_approve().returning(|_, _| Ok(doc_ref()));
    m
}

fn doc_store() -> MockDocStore {
    let mut m = MockDocStore::new();
    m.expect_file().returning(|_, _| Ok(b"abc".to_vec()));
    m
}

fn wa_flow() -> MockWaFlow {
    let mut m = MockWaFlow::new();
    m.expect_inbound()
        .returning(|_, _, _| Ok(InboundAck::Accepted { eyes: true }));
    m
}

fn asks() -> MockAsks {
    let mut m = MockAsks::new();
    m.expect_answer().returning(|_, _, _| Ok(()));
    m
}

/// One mounted route: a request that succeeds when its slots are set, and the contract status.
pub struct Case {
    pub method: &'static str,
    pub uri: &'static str,
    pub headers: Vec<(&'static str, &'static str)>,
    pub body: Vec<u8>,
    pub status: u16,
}

impl Case {
    /// The request, with `Authorization` dropped and then `auth` added when given.
    pub fn request_with(&self, auth: Option<&'static str>) -> Request<Body> {
        let mut b = Request::builder().method(self.method).uri(self.uri);
        for (k, v) in &self.headers {
            if !k.eq_ignore_ascii_case("authorization") {
                b = b.header(*k, *v);
            }
        }
        if let Some(v) = auth {
            b = b.header(header::AUTHORIZATION, v);
        }
        b.body(Body::from(self.body.clone())).unwrap()
    }

    pub fn request(&self) -> Request<Body> {
        let mut b = Request::builder().method(self.method).uri(self.uri);
        for (k, v) in &self.headers {
            b = b.header(*k, *v);
        }
        b.body(Body::from(self.body.clone())).unwrap()
    }

    /// True for the `/wa/*` and `/asks/*` routes, which need the bridge bearer check.
    pub fn bridge(&self) -> bool {
        self.uri.starts_with("/v1/wa/") || self.uri.starts_with("/v1/asks/")
    }

    pub fn name(&self) -> String {
        format!("{} {}", self.method, self.uri)
    }
}

fn golden(op: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/fixtures/endpoints")
        .join(op)
        .join("request.json");
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

const JSON: (&str, &str) = ("content-type", "application/json");
const BEARER: (&str, &str) = ("authorization", "Bearer bridge-secret");

fn ui() -> Vec<(&'static str, &'static str)> {
    vec![JSON, ("idempotency-key", "k-1"), ("x-source", "ui")]
}

fn ui_v(version: &'static str) -> Vec<(&'static str, &'static str)> {
    let mut h = ui();
    h.push(("if-match", version));
    h
}

fn wa() -> Vec<(&'static str, &'static str)> {
    vec![
        BEARER,
        JSON,
        ("idempotency-key", "k-1"),
        ("x-source", "wa"),
        ("x-actor", "+919800000001"),
        ("x-msg-id", "wamid.1"),
    ]
}

fn case(
    method: &'static str,
    uri: &'static str,
    headers: Vec<(&'static str, &'static str)>,
    body: impl Into<Vec<u8>>,
    status: u16,
) -> Case {
    Case {
        method,
        uri,
        headers,
        body: body.into(),
        status,
    }
}

/// Every route of the nine routers CR-045 and CR-049 mount, with its success status from
/// `contracts/openapi/paths/*.yaml`.
pub fn routes() -> Vec<Case> {
    let manual: Vec<(&str, &str)> = wa().into_iter().filter(|h| *h != JSON).collect();
    vec![
        case("POST", "/v1/trades", ui(), golden("createTrade"), 201),
        case("GET", "/v1/trades/101", vec![], "", 200),
        case(
            "PATCH",
            "/v1/trades/101",
            ui_v("2"),
            r#"{"premium_paise":"1"}"#,
            200,
        ),
        case("GET", "/v1/trades/101/events", vec![], "", 200),
        case(
            "POST",
            "/v1/trades/101/fix",
            ui_v("2"),
            r#"{"mcx_paise":"1"}"#,
            200,
        ),
        case("POST", "/v1/trades/101/cancel", ui_v("2"), "{}", 200),
        case(
            "POST",
            "/v1/trades/101/side-fix",
            ui_v("2"),
            r#"{"side":"sell"}"#,
            200,
        ),
        case(
            "POST",
            "/v1/trades/101/premium",
            ui_v("2"),
            r#"{"premium_paise":"1"}"#,
            200,
        ),
        case("POST", "/v1/parties", ui(), golden("createParty"), 201),
        case(
            "PATCH",
            "/v1/parties/7",
            ui_v("3"),
            golden("patchParty"),
            200,
        ),
        case(
            "POST",
            "/v1/parties/7/aliases",
            ui_v("3"),
            golden("addPartyAlias"),
            200,
        ),
        case(
            "POST",
            "/v1/parties/7/numbers",
            ui_v("3"),
            golden("addPartyNumber"),
            200,
        ),
        case(
            "POST",
            "/v1/parties/7/gst-cos",
            ui_v("3"),
            golden("addPartyGstCo"),
            200,
        ),
        case("POST", "/v1/receipts", wa(), golden("createReceipt"), 200),
        case(
            "POST",
            "/v1/bars/9001/same-distinct",
            wa(),
            golden("markBarSameDistinct"),
            200,
        ),
        case("PATCH", "/v1/bars/9001", ui_v("2"), golden("patchBar"), 200),
        case(
            "POST",
            "/v1/allotments/run",
            wa(),
            golden("runAllotment"),
            200,
        ),
        case(
            "POST",
            "/v1/allotments/manual",
            manual,
            b"PK\x03\x04".to_vec(),
            200,
        ),
        case(
            "GET",
            "/v1/allotments/impact?trade_id=101&patch=%7B%22premium_paise%22%3A%221%22%7D",
            vec![],
            "",
            200,
        ),
        case("POST", "/v1/dos", wa(), golden("createDo"), 201),
        case("POST", "/v1/dos/41/approve", wa(), "", 200),
        case("GET", "/v1/docs/7/v/3/file", vec![], "", 200),
        case(
            "POST",
            "/v1/deliveries",
            wa(),
            r#"{"allocations":[1],"delivery_date":"2026-12-04"}"#,
            200,
        ),
        case(
            "POST",
            "/v1/wa/inbound",
            vec![
                BEARER,
                JSON,
                ("idempotency-key", "3EB0A1B2C3D4"),
                ("x-elapsed-ms", "40"),
                ("x-budget-ms", "300"),
            ],
            golden("postWaInbound"),
            202,
        ),
        case("GET", "/v1/wa/outbox", vec![BEARER], "", 200),
        case(
            "POST",
            "/v1/wa/outbox/9/ack",
            vec![BEARER, JSON, ("idempotency-key", "ack-1")],
            golden("ackWaOutbox"),
            200,
        ),
        case(
            "POST",
            "/v1/asks/7/answer",
            vec![
                BEARER,
                JSON,
                ("idempotency-key", "3EB0ANSWER01"),
                ("x-source", "wa"),
                ("x-actor", "919800000001@s.whatsapp.net"),
                ("x-msg-id", "3EB0ANSWER01"),
            ],
            golden("answerAsk"),
            200,
        ),
    ]
}

/// A GET with no headers.
pub fn get_req(uri: &str) -> Request<Body> {
    Request::get(uri).body(Body::empty()).unwrap()
}

/// Sends one request in process through `app`.
pub async fn send(app: &Router, req: Request<Body>) -> Response {
    tower::ServiceExt::oneshot(app.clone(), req)
        .await
        .expect("infallible")
}

/// Asserts a problem+json response with this status and `code_num`; returns the body.
pub async fn assert_problem(case: &str, res: Response, status: u16, code_num: u16) -> Value {
    assert_eq!(res.status().as_u16(), status, "{case}: status");
    assert_eq!(
        res.headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/problem+json"),
        "{case}: content-type"
    );
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["code_num"], code_num, "{case}: code_num in {body}");
    assert_eq!(body["status"], status, "{case}: problem status in {body}");
    body
}

/// Asserts the unset-slot answer: 503 `BUSY` 3004 with `retry_after_ms`.
pub async fn assert_busy(case: &str, res: Response) {
    let body = assert_problem(case, res, 503, 3004).await;
    assert_eq!(body["code"], "BUSY", "{case}: code in {body}");
    assert!(
        body["retry_after_ms"].is_u64(),
        "{case}: retry_after_ms in {body}"
    );
}

/// Asserts the bearer answer: 401 `UNAUTHORIZED` 1005.
pub async fn assert_unauthorized(case: &str, res: Response) {
    let body = assert_problem(case, res, 401, 1005).await;
    assert_eq!(body["code"], "UNAUTHORIZED", "{case}: code in {body}");
}
