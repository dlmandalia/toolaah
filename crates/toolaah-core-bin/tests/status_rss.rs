//! CR-099: `GET /v1/status` on the started core-bin serves the process `rss_bytes` (`VmRSS`, read
//! at request time) next to `items` and `next_cursor`; Linux only, absent elsewhere. No other view
//! and no problem answer carries it (paths/read.yaml; evidence/U2.18/defects.md item 1).
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use common::*;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use toolaah_ports::*;

/// One HTTP/1.1 GET over a fresh connection: status and JSON body.
async fn get_json(addr: SocketAddr, path: &str) -> (u16, Value) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let req = format!("GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n");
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
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

fn one_page(item: &str) -> Page {
    let mut p = Page::default();
    p.items = vec![item.to_string()];
    p
}

/// `/v1/status` 200 has `items`, `next_cursor` and, on Linux, an integer `rss_bytes > 0`; on other
/// platforms the key is absent. `/v1/dashboard` and the 422/1001 answer carry no `rss_bytes`.
#[tokio::test]
async fn status_serves_rss_bytes() {
    let app = spawn_app(startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        |b, _| {
            let mut read = MockRead::new();
            read.expect_dashboard()
                .returning(|_| Ok(one_page(r#"{"counterparty_id":1}"#)));
            read.expect_status()
                .returning(|_| Ok(one_page(r#"{"trade_id":1}"#)));
            b.set_read(Arc::new(read));
        },
    ))
    .await;

    let (status, body) = get_json(app.addr, "/v1/status").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["items"],
        serde_json::json!([{"trade_id": 1}]),
        "{body}"
    );
    assert!(body.get("next_cursor").is_some(), "{body}");
    if cfg!(target_os = "linux") {
        let rss = body["rss_bytes"].as_i64();
        assert!(rss.is_some_and(|n| n > 0), "{body}");
    } else {
        assert!(body.get("rss_bytes").is_none(), "{body}");
    }

    let (status, body) = get_json(app.addr, "/v1/dashboard").await;
    assert_eq!(status, 200, "{body}");
    assert!(body.get("rss_bytes").is_none(), "{body}");

    let (status, body) = get_json(app.addr, "/v1/status?limit=201").await;
    assert_eq!(status, 422, "{body}");
    assert_eq!(body["code_num"].as_u64(), Some(1001), "{body}");
    assert!(body.get("rss_bytes").is_none(), "{body}");

    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

/// A failing `Read` port answers its problem response with no `rss_bytes`.
#[tokio::test]
async fn status_port_error_has_no_rss_bytes() {
    let app = spawn_app(startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        |b, _| {
            let mut read = MockRead::new();
            read.expect_status()
                .returning(|_| Err(Error::new(ErrorCode::Busy, "read busy")));
            b.set_read(Arc::new(read));
        },
    ))
    .await;
    let (status, body) = get_json(app.addr, "/v1/status").await;
    assert_eq!(status, 503, "{body}");
    assert_eq!(body["code_num"].as_u64(), Some(3004), "{body}");
    assert!(body.get("rss_bytes").is_none(), "{body}");
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}
