//! U1.60 M25 party write routes against `MockPartyService` (AT-FR-95-a, AT-FR-4-a; paths/parties.yaml).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on every mock closure; same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::error::Error as StdError;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::{Value, json};
use toolaah_api::routes::parties::router;
use toolaah_ports::{
    Error, ErrorCode, FieldErr, MockPartyService, Party, PartyCreate, PartyPatch, PartyRole,
    PartyService, Source, WriteCtx,
};
use toolaah_types::{LegalEntityId, PartyId, Version};
use tower::ServiceExt;

type TestResult = Result<(), Box<dyn StdError>>;

/// A request-error case: method, uri, headers, body and the expected `fields[0].path`.
type BadCase<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], String, &'a str);

/// One response: status, headers and the body as JSON (`Null` when empty).
struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

/// Headers of a UI write with no `If-Match`.
const UI: &[(&str, &str)] = &[
    ("Idempotency-Key", "k-1"),
    ("X-Source", "ui"),
    ("X-Actor", "ui"),
];

/// Headers of a UI write on an `{id}` route, sent with `If-Match: 3`.
const UI_V3: &[(&str, &str)] = &[
    ("Idempotency-Key", "k-1"),
    ("X-Source", "ui"),
    ("X-Actor", "ui"),
    ("If-Match", "3"),
];

fn serve(mock: MockPartyService) -> Router {
    let svc: Arc<dyn PartyService> = Arc::new(mock);
    router::<Arc<dyn PartyService>>().with_state(svc)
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
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await?;
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)?
    };
    Ok(Reply {
        status,
        headers,
        body,
    })
}

fn golden(op: &str, file: &str) -> Result<Value, Box<dyn StdError>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/fixtures/endpoints")
        .join(op)
        .join(file);
    Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
}

/// Party 7 as in the golden responses, at `version` with `display_name`.
fn party(version: i32, display_name: &str) -> Party {
    let mut body = PartyCreate::new("JJPL", display_name, LegalEntityId::new(12));
    body.tds_rate_bp = Some(10);
    body.roles = vec![PartyRole::Client];
    Party::new(PartyId::new(7), Version::new(version), body)
}

fn ui_ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

fn header(reply: &Reply, name: header::HeaderName) -> Option<&str> {
    reply.headers.get(name).and_then(|v| v.to_str().ok())
}

/// Asserts a problem+json reply with `status`, `code` and `code_num`.
fn assert_problem(reply: &Reply, status: u16, code: &str, code_num: u16) {
    assert_eq!(reply.status.as_u16(), status, "status of {:?}", reply.body);
    assert_eq!(
        header(reply, header::CONTENT_TYPE),
        Some("application/problem+json")
    );
    assert_eq!(reply.body.get("code"), Some(&json!(code)));
    assert_eq!(reply.body.get("code_num"), Some(&json!(code_num)));
    assert_eq!(reply.body.get("status"), Some(&json!(status)));
    assert_eq!(reply.body.get("title"), Some(&json!(code)));
    assert_eq!(
        reply.body.get("type"),
        Some(&json!(format!("urn:toolaah:err:{code}")))
    );
    assert_eq!(reply.body.get("trace_id"), Some(&json!("")));
}

/// The first `fields[]` entry of a problem body as `(path, rule)`.
fn first_field(reply: &Reply) -> Option<(&str, &str)> {
    let field = reply.body.get("fields")?.as_array()?.first()?;
    Some((field.get("path")?.as_str()?, field.get("rule")?.as_str()?))
}

/// Mock that fails the test on any service call.
fn no_calls() -> MockPartyService {
    let mut mock = MockPartyService::new();
    mock.expect_create().times(0);
    mock.expect_edit().times(0);
    mock.expect_add_alias().times(0);
    mock.expect_add_number().times(0);
    mock.expect_add_gst_co().times(0);
    mock
}

#[tokio::test]
async fn parties_implements_port_against_mock() -> TestResult {
    let mut mock = MockPartyService::new();
    let mut create = PartyCreate::new("JJPL", "JJ Precious Ltd", LegalEntityId::new(12));
    create.tds_rate_bp = Some(10);
    create.roles = vec![PartyRole::Client];
    mock.expect_create()
        .times(1)
        .withf(move |ctx, body| *ctx == ui_ctx() && *body == create)
        .returning(|_, _| Ok(party(1, "JJ Precious Ltd")));
    let mut patch = PartyPatch::default();
    patch.display_name = Some("JJ Precious Limited".to_owned());
    mock.expect_edit()
        .times(1)
        .withf(move |ctx, id, expected, p| {
            *ctx == ui_ctx()
                && *id == PartyId::new(7)
                && *expected == Version::new(3)
                && *p == patch
        })
        .returning(|_, _, _, _| Ok(party(4, "JJ Precious Limited")));
    mock.expect_add_alias()
        .times(1)
        .withf(|ctx, id, expected, alias| {
            *ctx == ui_ctx()
                && *id == PartyId::new(7)
                && *expected == Version::new(3)
                && alias == "JJ"
        })
        .returning(|_, _, _, _| Ok(party(4, "JJ Precious Ltd")));
    mock.expect_add_number()
        .times(1)
        .withf(|ctx, id, expected, number| {
            *ctx == ui_ctx()
                && *id == PartyId::new(7)
                && *expected == Version::new(3)
                && number == "+919800000001"
        })
        .returning(|_, _, _, _| Ok(party(4, "JJ Precious Ltd")));
    mock.expect_add_gst_co()
        .times(1)
        .withf(|ctx, id, expected, le| {
            *ctx == ui_ctx()
                && *id == PartyId::new(7)
                && *expected == Version::new(3)
                && *le == LegalEntityId::new(13)
        })
        .returning(|_, _, _, _| Ok(party(4, "JJ Precious Ltd")));
    let app = serve(mock);

    let cases = [
        ("createParty", "POST", "/parties", UI, 201, "1"),
        ("patchParty", "PATCH", "/parties/7", UI_V3, 200, "4"),
        (
            "addPartyAlias",
            "POST",
            "/parties/7/aliases",
            UI_V3,
            200,
            "4",
        ),
        (
            "addPartyNumber",
            "POST",
            "/parties/7/numbers",
            UI_V3,
            200,
            "4",
        ),
        (
            "addPartyGstCo",
            "POST",
            "/parties/7/gst-cos",
            UI_V3,
            200,
            "4",
        ),
    ];
    for (op, method, uri, headers, status, etag) in cases {
        let request = golden(op, "request.json")?.to_string();
        let reply = send(&app, method, uri, headers, &request).await?;
        assert_eq!(reply.status.as_u16(), status, "{op}: {:?}", reply.body);
        assert_eq!(reply.body, golden(op, "response.json")?, "{op}");
        assert_eq!(header(&reply, header::ETAG), Some(etag), "{op}");
        assert_eq!(
            header(&reply, header::CONTENT_TYPE),
            Some("application/json"),
            "{op}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn at_fr_95_a_parties_ui_write_source() -> TestResult {
    let mut mock = MockPartyService::new();
    // Twice: once with `X-Actor: ui`, once with no `X-Actor` (defaults to `ui`).
    mock.expect_create()
        .times(2)
        .withf(|ctx, _| ctx.source == Source::Ui && ctx.actor == "ui" && ctx.msg_id.is_none())
        .returning(|_, _| Ok(party(1, "JJ Precious Ltd")));
    mock.expect_edit()
        .times(1)
        .withf(|ctx, _, _, _| *ctx == ui_ctx())
        .returning(|_, _, _, _| Ok(party(4, "JJ Precious Limited")));
    mock.expect_add_alias()
        .times(1)
        .withf(|ctx, _, _, _| {
            ctx.source == Source::Wa
                && ctx.actor == "+919800000001"
                && ctx.msg_id.as_deref() == Some("wamid.1")
        })
        .returning(|_, _, _, _| Ok(party(4, "JJ Precious Ltd")));
    let app = serve(mock);

    let create = golden("createParty", "request.json")?.to_string();
    let reply = send(&app, "POST", "/parties", UI, &create).await?;
    assert_eq!(reply.status, StatusCode::CREATED);
    let no_actor = [("Idempotency-Key", "k-2"), ("X-Source", "ui")];
    let reply = send(&app, "POST", "/parties", &no_actor, &create).await?;
    assert_eq!(reply.status, StatusCode::CREATED);

    let patch = golden("patchParty", "request.json")?.to_string();
    let reply = send(&app, "PATCH", "/parties/7", UI_V3, &patch).await?;
    assert_eq!(reply.status, StatusCode::OK);

    let wa = [
        ("Idempotency-Key", "k-3"),
        ("X-Source", "wa"),
        ("X-Actor", "+919800000001"),
        ("X-Msg-Id", "wamid.1"),
        ("If-Match", "3"),
    ];
    let alias = golden("addPartyAlias", "request.json")?.to_string();
    let reply = send(&app, "POST", "/parties/7/aliases", &wa, &alias).await?;
    assert_eq!(reply.status, StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn at_fr_4_a_parties_any_field_no_role() -> TestResult {
    let mut code = PartyPatch::default();
    code.code = Some("JJP2".to_owned());
    let mut name = PartyPatch::default();
    name.display_name = Some("JJ Two".to_owned());
    let mut le = PartyPatch::default();
    le.legal_entity_id = Some(LegalEntityId::new(13));
    let mut tds = PartyPatch::default();
    tds.tds_rate_bp = Some(20);
    let mut roles = PartyPatch::default();
    roles.roles = Some(vec![PartyRole::Client, PartyRole::Supplier]);
    let mut all = PartyPatch::default();
    all.code = Some("JJP2".to_owned());
    all.display_name = Some("JJ Two".to_owned());
    all.legal_entity_id = Some(LegalEntityId::new(13));
    all.tds_rate_bp = Some(20);
    all.roles = Some(vec![PartyRole::Client, PartyRole::Supplier]);

    let cases = [
        (json!({"code": "JJP2"}), code),
        (json!({"display_name": "JJ Two"}), name),
        (json!({"legal_entity_id": 13}), le),
        (json!({"tds_rate_bp": 20}), tds),
        (json!({"roles": ["client", "supplier"]}), roles),
        (
            json!({
                "code": "JJP2",
                "display_name": "JJ Two",
                "legal_entity_id": 13,
                "tds_rate_bp": 20,
                "roles": ["client", "supplier"],
            }),
            all,
        ),
    ];
    let mut mock = MockPartyService::new();
    for (_, want) in &cases {
        let want = want.clone();
        mock.expect_edit()
            .times(1)
            .withf(move |_, _, _, patch| *patch == want)
            .returning(|_, _, _, _| Ok(party(4, "JJ Two")));
    }
    let app = serve(mock);
    // No `Authorization` header: every user is a master (FR-4).
    for (body, _) in &cases {
        let reply = send(&app, "PATCH", "/parties/7", UI_V3, &body.to_string()).await?;
        assert_eq!(reply.status, StatusCode::OK, "{body}: {:?}", reply.body);
    }
    Ok(())
}

#[tokio::test]
async fn parties_errors_typed_zero_writes() -> TestResult {
    let app = serve(no_calls());
    let create = golden("createParty", "request.json")?.to_string();
    let patch = golden("patchParty", "request.json")?.to_string();

    let no_if_match = [("Idempotency-Key", "k-1"), ("X-Source", "ui")];
    let reply = send(&app, "PATCH", "/parties/7", &no_if_match, &patch).await?;
    assert_problem(&reply, 428, "PRECONDITION_REQUIRED", 1006);

    let no_key = [("X-Source", "ui"), ("X-Actor", "ui")];
    let no_source = [("Idempotency-Key", "k-1"), ("X-Actor", "ui")];
    let bad_source = [("Idempotency-Key", "k-1"), ("X-Source", "sms")];
    let bad_if_match = [
        ("Idempotency-Key", "k-1"),
        ("X-Source", "ui"),
        ("If-Match", "v3"),
    ];
    let cases: [BadCase; 9] = [
        (
            "POST",
            "/parties",
            &no_key,
            create.clone(),
            "Idempotency-Key",
        ),
        ("POST", "/parties", &no_source, create.clone(), "X-Source"),
        ("POST", "/parties", &bad_source, create.clone(), "X-Source"),
        ("PATCH", "/parties/abc", UI_V3, patch.clone(), "id"),
        ("POST", "/parties", UI, "{not json".to_owned(), "body"),
        (
            "POST",
            "/parties",
            UI,
            json!({"code": "JJPL", "legal_entity_id": 12}).to_string(),
            "display_name",
        ),
        (
            "POST",
            "/parties",
            UI,
            json!({"code": "JJPL", "display_name": "JJ", "legal_entity_id": "12"}).to_string(),
            "legal_entity_id",
        ),
        (
            "PATCH",
            "/parties/7",
            UI_V3,
            json!({"roles": ["admin"]}).to_string(),
            "roles[0]",
        ),
        (
            "PATCH",
            "/parties/7",
            &bad_if_match,
            patch.clone(),
            "If-Match",
        ),
    ];
    for (method, uri, headers, body, path) in cases {
        let reply = send(&app, method, uri, headers, &body).await?;
        assert_problem(&reply, 422, "VALIDATION", 1001);
        assert_eq!(
            first_field(&reply).map(|(p, _)| p),
            Some(path),
            "{method} {uri} {body}"
        );
    }
    for (uri, body) in [
        ("/parties/7/aliases", json!({})),
        ("/parties/7/numbers", json!({"alias": "x"})),
        ("/parties/7/gst-cos", json!({"legal_entity_id": "13"})),
    ] {
        let reply = send(&app, "POST", uri, UI_V3, &body.to_string()).await?;
        assert_problem(&reply, 422, "VALIDATION", 1001);
    }

    let mut invalid = Error::new(ErrorCode::Validation, "display_name is empty");
    invalid
        .fields
        .push(FieldErr::new("display_name", "non_empty"));
    let service_errors = [
        (
            Error::new(ErrorCode::VersionStale, "stale"),
            409,
            "VERSION_STALE",
            2001,
        ),
        (
            Error::new(ErrorCode::NotFound, "no party 7"),
            404,
            "NOT_FOUND",
            1003,
        ),
        (invalid, 422, "VALIDATION", 1001),
        (
            Error::new(ErrorCode::Internal, "bug"),
            500,
            "INTERNAL",
            9001,
        ),
    ];
    for (err, status, code, num) in service_errors {
        let mut mock = MockPartyService::new();
        mock.expect_create().times(0);
        mock.expect_add_alias().times(0);
        mock.expect_add_number().times(0);
        mock.expect_add_gst_co().times(0);
        mock.expect_edit()
            .times(1)
            .return_once(move |_, _, _, _| Err(err));
        let reply = send(&serve(mock), "PATCH", "/parties/7", UI_V3, &patch).await?;
        assert_problem(&reply, status, code, num);
        if code == "VALIDATION" {
            assert_eq!(first_field(&reply), Some(("display_name", "non_empty")));
        }
    }
    Ok(())
}
