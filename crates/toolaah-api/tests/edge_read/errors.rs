//! Every error is a typed problem+json from contracts/errors.toml, and no failed request writes.

use axum::response::IntoResponse;
use toolaah_api::edge::Problem;
use toolaah_ports::{Error, ErrorCode, FieldErr, MockDb, MockRead, MockSettings, Setting};
use toolaah_types::{AskId, Version};

use crate::fakes::{app, assert_problem, get, patch, patch_with, send, split};

const ERRORS_TOML: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../contracts/errors.toml"
));

/// One `[[error]]` row: num, code, http, retry_after_ms.
struct Row {
    num: u16,
    code: String,
    http: Option<u16>,
    retry_after_ms: bool,
}

fn rows() -> Vec<Row> {
    ERRORS_TOML
        .split("[[error]]")
        .skip(1)
        .map(|block| {
            let value = |key: &str| {
                block.lines().find_map(|l| {
                    let (k, v) = l.split_once('=')?;
                    (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
                })
            };
            Row {
                num: value("num").and_then(|v| v.parse().ok()).expect("num"),
                code: value("code").expect("code"),
                http: value("http").and_then(|v| v.parse().ok()),
                retry_after_ms: value("retry_after_ms").as_deref() == Some("true"),
            }
        })
        .collect()
}

fn row(code: &str) -> Row {
    rows()
        .into_iter()
        .find(|r| r.code == code)
        .expect("code in errors.toml")
}

#[tokio::test]
async fn edge_read_errors_typed_zero_writes() {
    let mut settings = MockSettings::new();
    settings.expect_set().times(0);
    settings
        .expect_get()
        .returning(|k| Err(Error::new(ErrorCode::NotFound, format!("no setting {k}"))));
    let mut db = MockDb::new();
    db.expect_quorum_probe()
        .times(1)
        .returning(|| Err(Error::new(ErrorCode::QuorumLost, "standby gone")));
    let (no_writes, _clock) = app(MockRead::new(), settings, db);

    let big = format!("{{\"value\":\"{}\"}}", "x".repeat(512 * 1024));
    let cases = [
        (
            get("/v1/dashboard?limit=0"),
            422,
            "VALIDATION",
            Some("limit"),
        ),
        (
            get("/v1/status?limit=201"),
            422,
            "VALIDATION",
            Some("limit"),
        ),
        (
            get("/v1/pending?limit=ten"),
            422,
            "VALIDATION",
            Some("limit"),
        ),
        (
            get("/v1/events?object_id=abc"),
            422,
            "VALIDATION",
            Some("object_id"),
        ),
        (
            patch_with(
                "/v1/settings/ui.theme",
                &[("idempotency-key", "k"), ("x-source", "ui")],
                "{\"value\":1}",
            ),
            428,
            "PRECONDITION_REQUIRED",
            None,
        ),
        (
            patch_with(
                "/v1/settings/ui.theme",
                &[("if-match", "3"), ("x-source", "ui")],
                "{\"value\":1}",
            ),
            422,
            "VALIDATION",
            Some("Idempotency-Key"),
        ),
        (
            patch_with(
                "/v1/settings/ui.theme",
                &[
                    ("if-match", "3"),
                    ("idempotency-key", "k"),
                    ("x-source", "sheet"),
                ],
                "{\"value\":1}",
            ),
            422,
            "VALIDATION",
            Some("X-Source"),
        ),
        (
            patch_with(
                "/v1/settings/ui.theme",
                &[
                    ("if-match", "v3"),
                    ("idempotency-key", "k"),
                    ("x-source", "ui"),
                ],
                "{\"value\":1}",
            ),
            422,
            "VALIDATION",
            Some("If-Match"),
        ),
        (
            patch("/v1/settings/ui.theme", "{\"other\":1}"),
            422,
            "VALIDATION",
            Some("value"),
        ),
        (
            patch("/v1/settings/ui.theme", &big),
            413,
            "PAYLOAD_TOO_LARGE",
            None,
        ),
        (get("/v1/settings/nope"), 404, "NOT_FOUND", None),
        (get("/v1/readyz"), 503, "QUORUM_LOST", None),
    ];
    for (req, want, code, field) in cases {
        let what = format!("{} {}", req.method(), req.uri());
        let (status, headers, body) = send(&no_writes, req).await;
        assert_problem(status, &headers, &body, want, code);
        let r = row(code);
        assert_eq!(r.http, Some(want), "{what}: errors.toml http");
        assert_eq!(body["code_num"], r.num, "{what}");
        assert_eq!(
            body.get("retry_after_ms").is_some(),
            r.retry_after_ms,
            "{what}: {body}"
        );
        if let Some(path) = field {
            let paths: Vec<&str> = body["fields"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| f["path"].as_str())
                .collect();
            assert!(paths.contains(&path), "{what}: fields {body}");
        }
    }

    let mut settings = MockSettings::new();
    settings
        .expect_set()
        .times(1)
        .returning(|_, _, _, _| Err(Error::new(ErrorCode::VersionStale, "version 4 is current")));
    let (stale, _clock) = app(MockRead::new(), settings, MockDb::new());
    let (status, headers, body) =
        send(&stale, patch("/v1/settings/ui.theme", "{\"value\":1}")).await;
    assert_problem(status, &headers, &body, 409, "VERSION_STALE");
    assert_eq!(body["code_num"], 2001);

    let mut settings = MockSettings::new();
    settings
        .expect_get()
        .times(1)
        .returning(|k| Ok(Setting::new(k, Version::new(2), "not json")));
    let (bad_value, _clock) = app(MockRead::new(), settings, MockDb::new());
    let (status, headers, body) = send(&bad_value, get("/v1/settings/ui.theme")).await;
    assert_problem(status, &headers, &body, 500, "INTERNAL");
}

#[tokio::test]
async fn edge_read_errors_typed_zero_writes_problem_map() {
    let table = rows();
    assert_eq!(
        table.len(),
        ErrorCode::ALL.len(),
        "errors.toml and ErrorCode::ALL agree"
    );
    for &code in ErrorCode::ALL {
        let r = table
            .iter()
            .find(|r| r.num == code.num())
            .expect("code in errors.toml");
        let (want_status, want) = match r.http {
            Some(s) => (s, r),
            None => (
                500,
                table
                    .iter()
                    .find(|r| r.code == "INTERNAL")
                    .expect("INTERNAL"),
            ),
        };
        let (status, headers, body) =
            split(Problem::from(Error::new(code, "detail")).into_response()).await;
        assert_problem(status, &headers, &body, want_status, &want.code);
        assert_eq!(body["code_num"], want.num, "{}", r.code);
        assert_eq!(body["detail"], "detail", "{}", r.code);
        assert_eq!(
            body.get("retry_after_ms").is_some(),
            want.retry_after_ms,
            "{}: {body}",
            r.code
        );
        assert!(body.get("ask_id").is_none(), "{}", r.code);
    }

    let mut err = Error::new(ErrorCode::Ambiguous, "two readings");
    err.ask_id = Some(AskId::new(77));
    err.fields.push(FieldErr::new("side", "one_of"));
    let (status, headers, body) = split(Problem::from(err).into_response()).await;
    assert_problem(status, &headers, &body, 422, "AMBIGUOUS");
    assert_eq!(body["ask_id"], "77");
    assert_eq!(
        body["fields"],
        serde_json::json!([{"path": "side", "rule": "one_of"}])
    );
}

#[tokio::test]
async fn cr_043_settle_dup_held_and_ask_cas_failed_problem() {
    for (code, want, num) in [
        (ErrorCode::SettleDupHeld, "SETTLE_DUP_HELD", 2009),
        (ErrorCode::AskCasFailed, "ASK_CAS_FAILED", 2010),
    ] {
        let (status, headers, body) =
            split(Problem::from(Error::new(code, "detail")).into_response()).await;
        assert_problem(status, &headers, &body, 409, want);
        assert_eq!(body["code_num"], num, "{want}");
    }
}
