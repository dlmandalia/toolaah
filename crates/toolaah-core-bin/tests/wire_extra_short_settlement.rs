//! U2.60 `wire/extra_short_settlement.rs`: the API path runs the M23 FR-162 parser and turns a
//! reject into 400 problem+json 2029 `EXTRA_SHORT_SETTLEMENT_INVALID` (04-lld/11-delta-v057-api §3).

use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use toolaah_core_bin::wire::extra_short_settlement::parse::SettlementKind;
use toolaah_core_bin::wire::extra_short_settlement::{PROBLEM_BODY, check};
use toolaah_types::Money;

#[test]
fn wire_extra_short_settlement_templates_ok() {
    let extra = check("Extra billed @1,52,000 inv 83").ok();
    assert_eq!(extra.map(|s| s.kind), Some(SettlementKind::ExtraBilled));
    assert_eq!(
        extra.and_then(|s| s.rate),
        Some(Money::from_paise(15_200_000))
    );
    assert_eq!(extra.and_then(|s| s.invoice_no), Some("83"));

    let carry = check("Short carry fwd").ok();
    assert_eq!(carry.map(|s| s.kind), Some(SettlementKind::ShortCarryFwd));
    assert_eq!(carry.and_then(|s| s.rate), None);

    let diff = check("Short price diff @1,52,000").ok();
    assert_eq!(diff.map(|s| s.kind), Some(SettlementKind::ShortPriceDiff));
    assert_eq!(
        diff.and_then(|s| s.rate),
        Some(Money::from_paise(15_200_000))
    );
}

#[test]
fn wire_extra_short_settlement_reject_is_400_problem_json() {
    for text in ["Short write off", "", "   "] {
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
async fn wire_extra_short_settlement_reject_body_is_problem_body() {
    let Err(resp) = check("Short write off") else {
        panic!("a fourth kind was accepted");
    };
    let body = axum::body::to_bytes(resp.into_body(), 4096).await.ok();
    assert_eq!(body.as_deref(), Some(PROBLEM_BODY.as_bytes()));
}

#[test]
fn wire_extra_short_settlement_problem_body_2029() {
    for part in [
        "\"type\":\"urn:toolaah:err:EXTRA_SHORT_SETTLEMENT_INVALID\"",
        "\"title\":",
        "\"status\":400",
        "\"code\":\"EXTRA_SHORT_SETTLEMENT_INVALID\"",
        "\"code_num\":2029",
        "\"detail\":",
    ] {
        assert!(PROBLEM_BODY.contains(part), "missing {part}");
    }
    let json: serde_json::Value = serde_json::from_str(PROBLEM_BODY).unwrap_or_default();
    assert!(json.is_object(), "PROBLEM_BODY is not a JSON object");
    for input in ["Short write off", "write off"] {
        assert!(!PROBLEM_BODY.contains(input), "body echoes {input:?}");
    }
}
