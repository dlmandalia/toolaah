//! HTTP entry: 400 2026 on any date or party param in query, headers or body, before any permit or
//! transaction; otherwise the all-party report (api.md §1; R7, R8).

use std::time::Duration;

use toolaah_read::pending_delivery::{FORBIDDEN_PARAMS, ReportError};

use crate::{Plan, fixture_rows, service};

const WAIT: Duration = Duration::from_secs(2);

fn assert_2026(err: ReportError, name: &str) {
    assert!(
        matches!(&err, ReportError::Param { name: n } if n == name),
        "{err:?}"
    );
    assert_eq!(
        (err.code_num(), err.code(), err.http_status()),
        (2026, "PENDING_DELIVERY_PARAM", 400)
    );
}

#[tokio::test]
async fn pending_delivery_http_2026_on_query_key_without_query() {
    for name in FORBIDDEN_PARAMS {
        let (svc, log) = service(Plan::default(), WAIT);
        for query in [
            format!("{name}=2026-12-01"),
            format!("x=1&{}=2", name.to_uppercase()),
            name.to_string(),
        ] {
            let err = svc.http(&query, &[], b"").await.unwrap_err();
            assert_2026(err, name);
        }
        let log = log.lock().unwrap();
        assert_eq!((log.begins, log.queries.len()), (0, 0), "{name}");
    }
}

#[tokio::test]
async fn pending_delivery_http_2026_on_percent_encoded_query_key() {
    let (svc, log) = service(Plan::default(), WAIT);
    let err = svc.http("party%5Fid=2", &[], b"").await.unwrap_err();
    assert_2026(err, "party_id");
    let err = svc.http("as%5fOF=x", &[], b"").await.unwrap_err();
    assert_2026(err, "as_of");
    assert_eq!(log.lock().unwrap().begins, 0);
}

#[tokio::test]
async fn pending_delivery_http_2026_on_header_name() {
    for name in FORBIDDEN_PARAMS {
        let (svc, log) = service(Plan::default(), WAIT);
        let upper = name.to_uppercase();
        let err = svc.http("", &["accept", &upper], b"").await.unwrap_err();
        assert_2026(err, name);
        assert_eq!(log.lock().unwrap().begins, 0);
    }
}

#[tokio::test]
async fn pending_delivery_http_2026_on_body_key() {
    for name in FORBIDDEN_PARAMS {
        let (svc, log) = service(Plan::default(), WAIT);
        let body = format!(r#"{{"note": "x", "{}" : 5}}"#, name.to_uppercase());
        let err = svc.http("", &[], body.as_bytes()).await.unwrap_err();
        assert_2026(err, name);
        assert_eq!(log.lock().unwrap().begins, 0);
    }
}

#[tokio::test]
async fn pending_delivery_http_unrelated_params_run_all_party_report() {
    let (svc, log) = service(
        Plan {
            rows: fixture_rows(),
            ..Plan::default()
        },
        WAIT,
    );
    let body = svc
        .http(
            "format=json&dated=1",
            &["accept", "x-trace-id"],
            br#"{"note": "date is a word here", "dates": 1}"#,
        )
        .await
        .unwrap();
    assert!(
        body.starts_with(r#"{"sections":[{"party_id":1,"side":"buy""#),
        "{body}"
    );
    let log = log.lock().unwrap();
    assert_eq!((log.begins, log.commits, log.aborts), (1, 1, 0));
    assert_eq!(log.queries, [(1, None)]);
}
