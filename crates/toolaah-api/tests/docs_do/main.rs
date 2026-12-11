//! U1.62 M25 doc file and DO routes against `MockDocStore` / `MockDoService` (AT-FR-25-a;
//! paths/docs.yaml, paths/do.yaml).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on every mock closure; same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::error::Error as StdError;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::FromRef;
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::{Value, json};
use toolaah_api::routes::{r#do, docs};
use toolaah_ports::{
    AadhaarLast4, AuthorityLetter, Collector, DoCreate, DoService, DoWarning, DocRef, DocStore,
    Error, ErrorCode, FieldErr, MockDoService, MockDocStore, Source, WriteCtx,
};
use toolaah_types::{AskId, DocId, Money, TradeId, VaultId, Version};
use tower::ServiceExt;

type TestResult = Result<(), Box<dyn StdError>>;

/// A request-error case: method, uri, headers, body and an expected `fields[].path`.
type BadCase<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], &'a str, &'a str);

/// Both ports, as `AppState` will hold them (U1.64).
#[derive(Clone)]
struct TestState {
    docs: Arc<dyn DocStore>,
    dos: Arc<dyn DoService>,
}

impl FromRef<TestState> for Arc<dyn DocStore> {
    fn from_ref(state: &TestState) -> Self {
        state.docs.clone()
    }
}

impl FromRef<TestState> for Arc<dyn DoService> {
    fn from_ref(state: &TestState) -> Self {
        state.dos.clone()
    }
}

/// One response: status, headers and the raw body.
struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    bytes: Bytes,
}

impl Reply {
    fn json(&self) -> Result<Value, Box<dyn StdError>> {
        Ok(serde_json::from_slice(&self.bytes)?)
    }

    fn header(&self, name: header::HeaderName) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }
}

/// Headers of a WA write from `+911`, message `m-1`.
const WA: &[(&str, &str)] = &[
    ("Idempotency-Key", "k-1"),
    ("X-Source", "wa"),
    ("X-Actor", "+911"),
    ("X-Msg-Id", "m-1"),
    ("Content-Type", "application/json"),
];

fn serve(docs: MockDocStore, dos: MockDoService) -> Router {
    let state = TestState {
        docs: Arc::new(docs),
        dos: Arc::new(dos),
    };
    Router::new()
        .merge(docs::router::<TestState>())
        .merge(r#do::router::<TestState>())
        .with_state(state)
}

async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<Reply, Box<dyn StdError>> {
    let mut req = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let resp = app
        .clone()
        .oneshot(req.body(Body::from(body.to_owned()))?)
        .await?;
    Ok(Reply {
        status: resp.status(),
        headers: resp.headers().clone(),
        bytes: to_bytes(resp.into_body(), usize::MAX).await?,
    })
}

fn golden(op: &str, file: &str) -> Result<Value, Box<dyn StdError>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/fixtures/endpoints")
        .join(op)
        .join(file);
    Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
}

fn create_body() -> Result<String, Box<dyn StdError>> {
    Ok(golden("createDo", "request.json")?.to_string())
}

fn do_101() -> DoCreate {
    DoCreate::new(vec![TradeId::new(101)], VaultId::new(1))
}

fn wa_ctx() -> WriteCtx {
    let mut ctx = WriteCtx::new(Source::Wa, "+911");
    ctx.msg_id = Some("m-1".to_owned());
    ctx
}

fn doc_ref(version: i32) -> DocRef {
    DocRef::new(DocId::new(41), Version::new(version))
}

/// Asserts a problem+json reply with `status`, `code` and `code_num`; returns the body.
fn assert_problem(
    reply: &Reply,
    status: u16,
    code: &str,
    code_num: u16,
) -> Result<Value, Box<dyn StdError>> {
    let body = reply.json()?;
    assert_eq!(reply.status.as_u16(), status, "status of {body}");
    assert_eq!(
        reply.header(header::CONTENT_TYPE),
        Some("application/problem+json")
    );
    assert_eq!(body.get("code"), Some(&json!(code)), "{body}");
    assert_eq!(body.get("code_num"), Some(&json!(code_num)));
    assert_eq!(body.get("status"), Some(&json!(status)));
    assert_eq!(body.get("title"), Some(&json!(code)));
    assert_eq!(
        body.get("type"),
        Some(&json!(format!("urn:toolaah:err:{code}")))
    );
    Ok(body)
}

/// `fields[]` of a problem body as `(path, rule)` pairs.
fn fields(body: &Value) -> Vec<(String, String)> {
    body.get("fields")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|f| {
                    let text = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
                    (text("path"), text("rule"))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn no_file() -> MockDocStore {
    let mut mock = MockDocStore::new();
    mock.expect_file().times(0);
    mock.expect_add_version().times(0);
    mock
}

fn no_do() -> MockDoService {
    let mut mock = MockDoService::new();
    mock.expect_checks().times(0);
    mock.expect_pack().times(0);
    mock.expect_approve().times(0);
    mock
}

#[tokio::test]
async fn docs_do_at_fr_25_a_blocked_do_never_packs() -> TestResult {
    let mut dos = MockDoService::new();
    dos.expect_checks()
        .withf(|body| *body == do_101())
        .times(1)
        .returning(|_| {
            let mut err = Error::new(ErrorCode::BlockedDo, "vault code missing");
            err.fields.push(FieldErr::new("vault_id", "do_code"));
            err.ask_id = Some(AskId::new(5));
            Err(err)
        });
    dos.expect_pack().times(0);
    dos.expect_approve().times(0);
    let app = serve(no_file(), dos);

    let reply = send(&app, "POST", "/dos", WA, &create_body()?).await?;

    let body = assert_problem(&reply, 422, "BLOCKED_DO", 2006)?;
    assert_eq!(
        fields(&body),
        vec![("vault_id".to_owned(), "do_code".to_owned())]
    );
    assert_eq!(body.get("detail"), Some(&json!("vault code missing")));
    assert_eq!(body.get("ask_id"), Some(&json!("5")));
    assert_eq!(body.get("trace_id"), Some(&json!("k-1")));
    Ok(())
}

#[tokio::test]
async fn docs_do_at_fr_25_a_checks_pass_packs() -> TestResult {
    let mut dos = MockDoService::new();
    dos.expect_checks().times(1).returning(|_| Ok(None));
    dos.expect_pack().times(1).returning(|_, _| Ok(doc_ref(1)));
    dos.expect_approve().times(0);
    let app = serve(no_file(), dos);

    let reply = send(&app, "POST", "/dos", WA, &create_body()?).await?;

    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(reply.header(header::CONTENT_TYPE), Some("application/json"));
    assert_eq!(reply.header(header::ETAG), Some("1"));
    assert_eq!(reply.json()?, golden("createDo", "response.json")?);
    Ok(())
}

fn amount_warning() -> DoWarning {
    DoWarning::new(
        "invoice_amount_mismatch",
        Money::from_paise(270_045_101),
        Money::from_paise(270_045_000),
    )
}

#[tokio::test]
async fn docs_do_cr087_warning_in_201_body() -> TestResult {
    let mut dos = MockDoService::new();
    dos.expect_checks()
        .times(1)
        .returning(|_| Ok(Some(amount_warning())));
    dos.expect_pack().times(1).returning(|_, _| Ok(doc_ref(1)));
    dos.expect_approve().times(0);
    let app = serve(no_file(), dos);

    let reply = send(&app, "POST", "/dos", WA, &create_body()?).await?;

    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(reply.header(header::CONTENT_TYPE), Some("application/json"));
    assert_eq!(reply.header(header::ETAG), Some("1"));
    let body = reply.json()?;
    assert_eq!(
        body,
        json!({
            "id": 41,
            "version": 1,
            "warning": {
                "name": "invoice_amount_mismatch",
                "invoice_net_paise": 270_045_101,
                "allotted_paise": 270_045_000,
            },
        })
    );
    assert!(body["warning"]["invoice_net_paise"].is_i64());
    assert!(body["warning"]["allotted_paise"].is_i64());
    Ok(())
}

#[tokio::test]
async fn docs_do_cr087_no_warning_body_is_id_and_version() -> TestResult {
    let mut dos = MockDoService::new();
    dos.expect_checks().times(1).returning(|_| Ok(None));
    dos.expect_pack().times(1).returning(|_, _| Ok(doc_ref(1)));
    dos.expect_approve().times(0);
    let app = serve(no_file(), dos);

    let reply = send(&app, "POST", "/dos", WA, &create_body()?).await?;

    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(reply.header(header::ETAG), Some("1"));
    assert_eq!(&reply.bytes[..], br#"{"id":41,"version":1}"#);
    Ok(())
}

#[tokio::test]
async fn docs_do_cr087_warning_then_pack_error_is_the_problem() -> TestResult {
    let mut dos = MockDoService::new();
    dos.expect_checks()
        .times(1)
        .returning(|_| Ok(Some(amount_warning())));
    dos.expect_pack()
        .times(1)
        .returning(|_, _| Err(Error::new(ErrorCode::SeriesConflict, "pack failed")));
    dos.expect_approve().times(0);
    let app = serve(no_file(), dos);

    let reply = send(&app, "POST", "/dos", WA, &create_body()?).await?;

    let body = assert_problem(&reply, 409, "SERIES_CONFLICT", 2007)?;
    assert!(body.get("warning").is_none(), "{body}");
    Ok(())
}

/// CR-094: `pack` re-runs the checks under the trade lock, so its `BLOCKED_DO` is answered like
/// one from `checks`, and the preview's warning is dropped.
#[tokio::test]
async fn docs_do_cr094_warning_then_pack_blocked_is_the_problem() -> TestResult {
    let mut dos = MockDoService::new();
    dos.expect_checks()
        .times(1)
        .returning(|_| Ok(Some(amount_warning())));
    dos.expect_pack().times(1).returning(|_, _| {
        let mut err = Error::new(ErrorCode::BlockedDo, "DO check failed");
        err.fields
            .push(FieldErr::new("invoice.bars", "invoice_bars_mismatch"));
        Err(err)
    });
    dos.expect_approve().times(0);
    let app = serve(no_file(), dos);

    let reply = send(&app, "POST", "/dos", WA, &create_body()?).await?;

    let body = assert_problem(&reply, 422, "BLOCKED_DO", 2006)?;
    assert_eq!(
        fields(&body),
        vec![(
            "invoice.bars".to_owned(),
            "invoice_bars_mismatch".to_owned()
        )]
    );
    assert!(body.get("warning").is_none(), "{body}");
    Ok(())
}

#[test]
fn docs_do_cr087_warning_log_line() {
    let line = r#do::warning_log_line(DocId::new(41), &amount_warning());
    assert_eq!(
        line,
        "toolaah-api: DO 41 warning invoice_amount_mismatch invoice_net_paise=270045101 \
         allotted_paise=270045000"
    );
    // Only the DO id and the two paise integers: no header, key, actor or collector field.
    let fields: Vec<&str> = line.split(' ').collect();
    assert_eq!(fields.len(), 7, "{line}");
    let line = r#do::warning_log_line(
        DocId::new(-3),
        &DoWarning::new(
            "invoice_amount_mismatch",
            Money::from_paise(-1),
            Money::from_paise(0),
        ),
    );
    assert_eq!(
        line,
        "toolaah-api: DO -3 warning invoice_amount_mismatch invoice_net_paise=-1 allotted_paise=0"
    );
}

fn rate_missing_warning() -> DoWarning {
    DoWarning::without_allotted("rate_missing", Money::from_paise(270_045_101))
}

/// CR-107: a `rate_missing` warning has no allotted amount, so the 201 `warning` has no
/// `allotted_paise` key.
#[tokio::test]
async fn docs_do_cr107_rate_missing_in_201_body() -> TestResult {
    let mut dos = MockDoService::new();
    dos.expect_checks()
        .times(1)
        .returning(|_| Ok(Some(rate_missing_warning())));
    dos.expect_pack().times(1).returning(|_, _| Ok(doc_ref(1)));
    dos.expect_approve().times(0);
    let app = serve(no_file(), dos);

    let reply = send(&app, "POST", "/dos", WA, &create_body()?).await?;

    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(reply.header(header::CONTENT_TYPE), Some("application/json"));
    assert_eq!(reply.header(header::ETAG), Some("1"));
    let body = reply.json()?;
    assert_eq!(
        body,
        json!({
            "id": 41,
            "version": 1,
            "warning": {
                "name": "rate_missing",
                "invoice_net_paise": 270_045_101,
            },
        })
    );
    assert!(body["warning"].get("allotted_paise").is_none(), "{body}");
    Ok(())
}

#[test]
fn docs_do_cr107_rate_missing_log_line() {
    let line = r#do::warning_log_line(DocId::new(41), &rate_missing_warning());
    assert_eq!(
        line,
        "toolaah-api: DO 41 warning rate_missing invoice_net_paise=270045101"
    );
    assert!(!line.contains("allotted_paise="), "{line}");
}

#[tokio::test]
async fn docs_do_implements_port_against_mock_create_do() -> TestResult {
    let mut dos = MockDoService::new();
    dos.expect_checks()
        .withf(|body| *body == do_101())
        .times(1)
        .returning(|_| Ok(None));
    dos.expect_pack()
        .withf(|ctx, body| *ctx == wa_ctx() && *body == do_101())
        .times(1)
        .returning(|_, _| Ok(doc_ref(1)));
    dos.expect_approve().times(0);
    let app = serve(no_file(), dos);

    let reply = send(&app, "POST", "/dos", WA, &create_body()?).await?;

    assert_eq!(reply.status, StatusCode::CREATED);
    Ok(())
}

#[tokio::test]
async fn docs_do_implements_port_against_mock_ui_actor_defaults() -> TestResult {
    let mut dos = MockDoService::new();
    dos.expect_checks().times(1).returning(|_| Ok(None));
    dos.expect_pack()
        .withf(|ctx, _| *ctx == WriteCtx::new(Source::Ui, "ui"))
        .times(1)
        .returning(|_, _| Ok(doc_ref(1)));
    dos.expect_approve().times(0);
    let app = serve(no_file(), dos);
    let headers = [
        ("Idempotency-Key", "k-1"),
        ("X-Source", "ui"),
        ("Content-Type", "application/json; charset=utf-8"),
    ];

    let reply = send(&app, "POST", "/dos", &headers, &create_body()?).await?;

    assert_eq!(reply.status, StatusCode::CREATED);
    Ok(())
}

#[tokio::test]
async fn docs_do_implements_port_against_mock_approve_do() -> TestResult {
    let mut dos = MockDoService::new();
    dos.expect_checks().times(0);
    dos.expect_pack().times(0);
    dos.expect_approve()
        .withf(|ctx, id| *ctx == wa_ctx() && *id == DocId::new(41))
        .times(1)
        .returning(|_, _| Ok(doc_ref(2)));
    let app = serve(no_file(), dos);

    // Any body is ignored.
    let reply = send(&app, "POST", "/dos/41/approve", WA, "not json").await?;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header(header::CONTENT_TYPE), Some("application/json"));
    assert_eq!(reply.header(header::ETAG), Some("2"));
    assert_eq!(reply.json()?, golden("approveDo", "response.json")?);
    Ok(())
}

#[tokio::test]
async fn docs_do_implements_port_against_mock_get_doc_file() -> TestResult {
    let mut docs = MockDocStore::new();
    docs.expect_file()
        .withf(|id, ver| *id == DocId::new(7) && *ver == 3)
        .times(1)
        .returning(|_, _| Ok(b"abc".to_vec()));
    docs.expect_add_version().times(0);
    let app = serve(docs, no_do());

    let reply = send(&app, "GET", "/docs/7/v/3/file", &[], "").await?;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.header(header::CONTENT_TYPE),
        Some("application/octet-stream")
    );
    assert_eq!(&reply.bytes[..], b"abc");
    assert_eq!(
        reply.header(header::ETAG),
        Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
    Ok(())
}

#[tokio::test]
async fn docs_do_implements_port_against_mock_get_doc_file_binary() -> TestResult {
    let bytes: Vec<u8> = (0..=255).collect();
    let sent = bytes.clone();
    let mut docs = MockDocStore::new();
    docs.expect_file()
        .times(1)
        .returning(move |_, _| Ok(sent.clone()));
    docs.expect_add_version().times(0);
    let app = serve(docs, no_do());

    let reply = send(&app, "GET", "/docs/7/v/2147483647/file", &[], "").await?;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(&reply.bytes[..], &bytes[..]);
    let etag = reply.header(header::ETAG).unwrap_or("");
    assert_eq!(etag.len(), 64);
    assert!(
        etag.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    Ok(())
}

#[tokio::test]
async fn docs_do_errors_typed_zero_writes_request_checks() -> TestResult {
    let body = create_body()?;
    let no_key: Vec<_> = WA
        .iter()
        .copied()
        .filter(|h| h.0 != "Idempotency-Key")
        .collect();
    let no_source: Vec<_> = WA.iter().copied().filter(|h| h.0 != "X-Source").collect();
    let no_actor: Vec<_> = WA.iter().copied().filter(|h| h.0 != "X-Actor").collect();
    let no_type: Vec<_> = WA
        .iter()
        .copied()
        .filter(|h| h.0 != "Content-Type")
        .collect();
    let mut bad_source = no_source.clone();
    bad_source.push(("X-Source", "sms"));
    let mut text_type = no_type.clone();
    text_type.push(("Content-Type", "text/plain"));
    let cases: Vec<BadCase> = vec![
        ("POST", "/dos", &no_key, &body, "header.Idempotency-Key"),
        ("POST", "/dos", &no_source, &body, "header.X-Source"),
        ("POST", "/dos", &bad_source, &body, "header.X-Source"),
        ("POST", "/dos", &no_actor, &body, "header.X-Actor"),
        ("POST", "/dos", &no_type, &body, "header.Content-Type"),
        ("POST", "/dos", &text_type, &body, "header.Content-Type"),
        (
            "POST",
            "/dos",
            WA,
            r#"{"trade_ids":[],"vault_id":1}"#,
            "trade_ids",
        ),
        (
            "POST",
            "/dos",
            WA,
            r#"{"trade_ids":["x"],"vault_id":1}"#,
            "trade_ids[0]",
        ),
        ("POST", "/dos", WA, r#"{"trade_ids":[101]}"#, "vault_id"),
        (
            "POST",
            "/dos",
            WA,
            r#"{"trade_ids":[101],"vault_id":"1"}"#,
            "vault_id",
        ),
        (
            "POST",
            "/dos",
            WA,
            r#"{"trade_ids":101,"vault_id":1}"#,
            "trade_ids",
        ),
        ("POST", "/dos", WA, r#"{"trade_ids":[101],"#, "body"),
        ("POST", "/dos", WA, "[]", "body"),
        ("POST", "/dos/abc/approve", WA, "", "path.id"),
        (
            "POST",
            "/dos/41/approve",
            &no_key,
            "",
            "header.Idempotency-Key",
        ),
        ("POST", "/dos/41/approve", &no_actor, "", "header.X-Actor"),
        ("GET", "/docs/7/v/0/file", &[], "", "path.n"),
        ("GET", "/docs/7/v/-1/file", &[], "", "path.n"),
        ("GET", "/docs/7/v/2147483648/file", &[], "", "path.n"),
        ("GET", "/docs/7/v/1.5/file", &[], "", "path.n"),
        ("GET", "/docs/x/v/1/file", &[], "", "path.id"),
    ];
    for (method, uri, headers, body, path) in cases {
        let app = serve(no_file(), no_do());
        let reply = send(&app, method, uri, headers, body).await?;
        let problem = assert_problem(&reply, 422, "VALIDATION", 1001)?;
        let paths: Vec<_> = fields(&problem).into_iter().map(|(p, _)| p).collect();
        assert!(
            paths.iter().any(|p| p == path),
            "{method} {uri} {body}: {path} not in {paths:?}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn docs_do_errors_typed_zero_writes_non_utf8_header() -> TestResult {
    let app = serve(no_file(), no_do());
    let req = Request::builder()
        .method("POST")
        .uri("/dos/41/approve")
        .header("Idempotency-Key", "k-1")
        .header("X-Source", "ui")
        .header("X-Actor", header::HeaderValue::from_bytes(b"\xff")?)
        .body(Body::empty())?;
    let resp = app.oneshot(req).await?;
    let reply = Reply {
        status: resp.status(),
        headers: resp.headers().clone(),
        bytes: to_bytes(resp.into_body(), usize::MAX).await?,
    };
    let problem = assert_problem(&reply, 422, "VALIDATION", 1001)?;
    assert_eq!(
        fields(&problem),
        vec![("header.X-Actor".to_owned(), "type".to_owned())]
    );
    Ok(())
}

#[tokio::test]
async fn docs_do_errors_typed_zero_writes_file_not_found() -> TestResult {
    let mut docs = MockDocStore::new();
    docs.expect_file()
        .times(1)
        .returning(|_, _| Err(Error::new(ErrorCode::NotFound, "no version 3")));
    docs.expect_add_version().times(0);
    let app = serve(docs, no_do());

    let reply = send(&app, "GET", "/docs/7/v/3/file", &[], "").await?;

    let body = assert_problem(&reply, 404, "NOT_FOUND", 1003)?;
    assert_eq!(body.get("detail"), Some(&json!("no version 3")));
    assert_eq!(body.get("trace_id"), Some(&json!("")));
    Ok(())
}

#[tokio::test]
async fn docs_do_errors_typed_zero_writes_pack_errors() -> TestResult {
    let cases = [
        (ErrorCode::SeriesConflict, 409, "SERIES_CONFLICT", 2007),
        (ErrorCode::AiExhausted, 500, "INTERNAL", 9001),
    ];
    for (port_code, status, code, code_num) in cases {
        let mut dos = MockDoService::new();
        dos.expect_checks().times(1).returning(|_| Ok(None));
        dos.expect_pack()
            .times(1)
            .returning(move |_, _| Err(Error::new(port_code, "pack failed")));
        dos.expect_approve().times(0);
        let app = serve(no_file(), dos);

        let reply = send(&app, "POST", "/dos", WA, &create_body()?).await?;

        let body = assert_problem(&reply, status, code, code_num)?;
        assert_eq!(body.get("trace_id"), Some(&json!("k-1")));
    }
    Ok(())
}

#[tokio::test]
async fn docs_do_errors_typed_zero_writes_approve_errors() -> TestResult {
    let cases = [
        (ErrorCode::NotFound, 404, "NOT_FOUND", 1003),
        (ErrorCode::Busy, 503, "BUSY", 3004),
    ];
    for (port_code, status, code, code_num) in cases {
        let mut dos = MockDoService::new();
        dos.expect_checks().times(0);
        dos.expect_pack().times(0);
        dos.expect_approve()
            .times(1)
            .returning(move |_, _| Err(Error::new(port_code, "approve failed")));
        let app = serve(no_file(), dos);

        let reply = send(&app, "POST", "/dos/41/approve", WA, "").await?;

        let body = assert_problem(&reply, status, code, code_num)?;
        assert_eq!(body.get("trace_id"), Some(&json!("k-1")));
        assert_eq!(body.get("detail"), Some(&json!("approve failed")));
    }
    Ok(())
}

/// A `POST /dos` body for trade 101 / vault 1 with these extra top-level keys.
fn body_with(extra: Value) -> String {
    let mut body = json!({"trade_ids": [101], "vault_id": 1});
    for (k, v) in extra.as_object().into_iter().flatten() {
        body[k] = v.clone();
    }
    body.to_string()
}

fn good_collector() -> Value {
    json!({"name": " ramesh kumar ", "aadhaar_last4": "0912"})
}

fn good_letter() -> Value {
    json!({"collector_name": "Ramesh  Kumar", "aadhaar_last4": "0912", "letter_ref": "AL-1"})
}

#[tokio::test]
async fn docs_do_cr086_ac6_bad_last4_is_validation_without_digits() -> TestResult {
    let bad = [
        json!("12345678"),
        json!("123"),
        json!("12a4"),
        json!(""),
        json!(1234),
    ];
    let leaks = ["12345678", "5678", "1234", "123", "12a4"];
    for value in bad {
        let mut collector = good_collector();
        collector["aadhaar_last4"] = value.clone();
        let mut letter = good_letter();
        letter["aadhaar_last4"] = value.clone();
        let bodies = [
            body_with(json!({"collector": collector, "authority_letter": good_letter()})),
            body_with(json!({"collector": good_collector(), "authority_letter": letter})),
        ];
        for body in bodies {
            let app = serve(no_file(), no_do());
            let reply = send(&app, "POST", "/dos", WA, &body).await?;
            let problem = assert_problem(&reply, 422, "VALIDATION", 1001)?;
            assert_eq!(
                fields(&problem),
                vec![("collector".to_owned(), "aadhaar_last4_format".to_owned())],
                "{body}"
            );
            let raw = String::from_utf8_lossy(&reply.bytes);
            for leak in leaks {
                assert!(!raw.contains(leak), "{leak} echoed for {body}: {raw}");
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn docs_do_cr086_ac6_collector_text_fields() -> TestResult {
    let cases: Vec<(Value, &str)> = vec![
        (json!({"collector": {"aadhaar_last4": "0912"}}), "required"),
        (
            json!({"collector": {"name": "  ", "aadhaar_last4": "0912"}}),
            "required",
        ),
        (
            json!({"collector": {"name": 7, "aadhaar_last4": "0912"}}),
            "type",
        ),
        (json!({"collector": "Ramesh"}), "type"),
        (json!({"authority_letter": [1]}), "type"),
        (
            json!({"authority_letter": {"aadhaar_last4": "0912", "letter_ref": "AL-1"}}),
            "required",
        ),
        (
            json!({"authority_letter": {"collector_name": "", "aadhaar_last4": "0912", "letter_ref": "AL-1"}}),
            "required",
        ),
        (
            json!({"authority_letter": {"collector_name": "R", "aadhaar_last4": "0912"}}),
            "required",
        ),
        (
            json!({"authority_letter": {"collector_name": "R", "aadhaar_last4": "0912", "letter_ref": " "}}),
            "required",
        ),
        (
            json!({"authority_letter": {"collector_name": "R", "aadhaar_last4": "0912", "letter_ref": false}}),
            "type",
        ),
    ];
    for (extra, rule) in cases {
        let body = body_with(extra);
        let app = serve(no_file(), no_do());
        let reply = send(&app, "POST", "/dos", WA, &body).await?;
        let problem = assert_problem(&reply, 422, "VALIDATION", 1001)?;
        assert_eq!(
            fields(&problem),
            vec![("collector".to_owned(), rule.to_owned())],
            "{body}"
        );
        assert!(!String::from_utf8_lossy(&reply.bytes).contains("0912"));
    }
    Ok(())
}

#[tokio::test]
async fn docs_do_cr086_ac7_valid_body_reaches_port() -> TestResult {
    let last4 = AadhaarLast4::parse("0912")?;
    let want = do_101().with_collector(
        Some(Collector::new(" ramesh kumar ".to_owned(), last4)),
        Some(AuthorityLetter::new(
            "Ramesh  Kumar".to_owned(),
            last4,
            "AL-1".to_owned(),
        )),
    );
    let (checked, packed) = (want.clone(), want);
    let mut dos = MockDoService::new();
    dos.expect_checks()
        .withf(move |body| *body == checked)
        .times(1)
        .returning(|_| Ok(None));
    dos.expect_pack()
        .withf(move |ctx, body| *ctx == wa_ctx() && *body == packed)
        .times(1)
        .returning(|_, _| Ok(doc_ref(1)));
    dos.expect_approve().times(0);
    let app = serve(no_file(), dos);
    let body = body_with(json!({"collector": good_collector(), "authority_letter": good_letter()}));

    let reply = send(&app, "POST", "/dos", WA, &body).await?;

    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(reply.header(header::ETAG), Some("1"));
    assert_eq!(reply.json()?, golden("createDo", "response.json")?);
    Ok(())
}

#[tokio::test]
async fn docs_do_cr086_null_collector_is_absent() -> TestResult {
    let mut dos = MockDoService::new();
    dos.expect_checks()
        .withf(|body| *body == do_101())
        .times(1)
        .returning(|_| Ok(None));
    dos.expect_pack()
        .withf(|_, body| *body == do_101())
        .times(1)
        .returning(|_, _| Ok(doc_ref(1)));
    dos.expect_approve().times(0);
    let app = serve(no_file(), dos);
    let body = body_with(json!({"collector": null, "authority_letter": null}));

    let reply = send(&app, "POST", "/dos", WA, &body).await?;

    assert_eq!(reply.status, StatusCode::CREATED);
    Ok(())
}
