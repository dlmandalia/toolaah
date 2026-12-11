//! U2.63 `wire/net_fix.rs`: the API path runs the M23 `net_fix` reply parser and turns a reject into
//! 400 problem+json 2032 `NET_FIX_INVALID` that never echoes the input
//! (04-lld/12-delta-v061-api.md §1, §5).

use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use toolaah_core_bin::wire::net_fix::parse::HELP_TEXT;
use toolaah_core_bin::wire::net_fix::{PROBLEM_BODY, check};
use toolaah_types::Money;

#[test]
fn wire_net_fix_accepted_is_ok() {
    let got = check("1,52,000 -400").ok();
    assert_eq!(got.map(|f| f.mcx), Some(Money::from_paise(15_200_000)));
    assert_eq!(got.map(|f| f.prem), Some(Money::from_paise(-40_000)));
    assert_eq!(got.map(|f| f.rate), Some(Money::from_paise(15_160_000)));
    assert!(check("152000 500").is_ok());
}

#[test]
fn wire_net_fix_reject_is_400_problem_json() {
    for text in ["<script>9 9 9", "", "152000", "100 -100"] {
        let Err(resp) = check(text) else {
            panic!("{text:?} was accepted");
        };
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "case {text:?}");
        assert_eq!(
            resp.headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/problem+json"),
            "case {text:?}"
        );
    }
}

#[tokio::test]
async fn wire_net_fix_reject_body_is_problem_body() {
    let marker = "<script>9 9 9";
    let Err(resp) = check(marker) else {
        panic!("the marker was accepted");
    };
    let body = axum::body::to_bytes(resp.into_body(), 4096).await.ok();
    assert_eq!(body.as_deref(), Some(PROBLEM_BODY.as_bytes()));
    let text = String::from_utf8(body.unwrap_or_default().to_vec()).unwrap_or_default();
    assert!(text.contains("\"code_num\":2032"));
    assert!(!text.contains(marker), "body echoes the input");
    assert!(!text.contains("<script>"), "body echoes the input");
}

#[test]
fn wire_net_fix_problem_body_2032() {
    for part in [
        "\"type\":\"urn:toolaah:err:NET_FIX_INVALID\"",
        "\"title\":",
        "\"status\":400",
        "\"code\":\"NET_FIX_INVALID\"",
        "\"code_num\":2032",
        "\"detail\":",
    ] {
        assert!(PROBLEM_BODY.contains(part), "missing {part}");
    }
    let json: serde_json::Value = serde_json::from_str(PROBLEM_BODY).unwrap_or_default();
    assert!(json.is_object(), "PROBLEM_BODY is not a JSON object");
    assert_eq!(
        json["detail"].as_str(),
        Some(HELP_TEXT),
        "detail is the help text"
    );
}
