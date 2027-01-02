//! Client and extractor tests: no stack needed, run on every `cargo test`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use super::http::{self, HttpError};
use super::json::{self, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::thread;
use std::time::Duration;

const SHORT: Duration = Duration::from_millis(300);

/// Reads one request (head plus a `Content-Length` body) and returns it.
fn read_request(stream: &std::net::TcpStream) -> String {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut head = String::new();
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() == 0 {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap();
        }
        head.push_str(&line);
        if line == "\r\n" {
            break;
        }
    }
    let mut body = vec![0; len];
    reader.read_exact(&mut body).unwrap();
    head + &String::from_utf8(body).unwrap()
}

/// A full reply with a correct `Content-Length` for `body`.
fn reply(status: &str, content_type: &str, body: &str) -> Option<String> {
    Some(format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    ))
}

/// Answers one connection with `reply` (or never, when `None`) and hands
/// the request it read back on the returned channel.
fn fake(reply: Option<String>) -> (SocketAddr, std::sync::mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let req = read_request(&stream);
        tx.send(req).unwrap();
        match reply {
            Some(r) => stream.write_all(r.as_bytes()).unwrap(),
            None => thread::sleep(SHORT * 4),
        }
    });
    (addr, rx)
}

#[test]
fn ok_json_reply_is_read_and_extracted() {
    let (addr, rx) = fake(reply(
        "200 OK",
        "application/json",
        r#"{"items":[{"id":7,"amount_rupee":"35455","ok":true}],"n":null}"#,
    ));
    let headers = [
        ("Idempotency-Key", "k-1".to_string()),
        ("X-Actor", "919800000101".to_string()),
    ];
    let resp = http::request(addr, "POST", "/v1/x", &headers, Some("{\"a\":1}"), SHORT).unwrap();
    assert_eq!(resp.status, 200);
    assert!(resp.is_success());
    assert!(!resp.is_problem());
    let v = json::parse(&resp.body).unwrap();
    let rows = v.items().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get("id").and_then(Value::as_i64), Some(7));
    assert_eq!(
        rows[0].get("amount_rupee").and_then(Value::as_i64),
        Some(35455)
    );
    assert_eq!(rows[0].get("ok"), Some(&Value::Bool(true)));
    assert_eq!(v.get("n"), Some(&Value::Null));

    let req = rx.recv().unwrap();
    assert!(req.starts_with("POST /v1/x HTTP/1.1\r\n"), "{req}");
    assert!(req.contains("Content-Type: application/json\r\n"), "{req}");
    assert!(req.contains("Idempotency-Key: k-1\r\n"), "{req}");
    assert!(req.contains("X-Actor: 919800000101\r\n"), "{req}");
    assert!(req.contains("Connection: close\r\n"), "{req}");
    assert!(req.ends_with("\r\n\r\n{\"a\":1}"), "{req}");
}

#[test]
fn problem_json_4xx_is_a_reply_not_an_error() {
    let (addr, _rx) = fake(reply(
        "422 Unprocessable Entity",
        "application/problem+json",
        r#"{"code":"VALIDATION","code_num":1001,"fields":[]}"#,
    ));
    let resp = http::request(addr, "GET", "/v1/y", &[], None, SHORT).unwrap();
    assert_eq!(resp.status, 422);
    assert!(!resp.is_success());
    assert!(resp.is_problem());
    let v = json::parse(&resp.body).unwrap();
    assert_eq!(v.get("code").and_then(Value::as_str), Some("VALIDATION"));
    assert_eq!(v.get("code_num").and_then(Value::as_i64), Some(1001));
}

#[test]
fn chunked_body_is_joined() {
    let (addr, _rx) = fake(Some(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: application/json\r\n\r\n\
         5\r\n[1,\"a\r\n5\r\n\\\"b\"]\r\n0\r\n\r\n"
            .to_string(),
    ));
    let resp = http::request(addr, "GET", "/c", &[], None, SHORT).unwrap();
    assert_eq!(resp.body, "[1,\"a\\\"b\"]");
    let v = json::parse(&resp.body).unwrap();
    assert_eq!(
        v,
        Value::Array(vec![
            Value::Number("1".into()),
            Value::String("a\"b".into())
        ])
    );
}

#[test]
fn silent_server_times_out() {
    let (addr, _rx) = fake(None);
    let err = http::request(addr, "GET", "/slow", &[], None, SHORT).unwrap_err();
    assert_eq!(err, HttpError::Timeout);
}

#[test]
fn malformed_reply_is_an_error() {
    let (addr, _rx) = fake(Some("garbage\r\n\r\n".to_string()));
    let err = http::request(addr, "GET", "/bad", &[], None, SHORT).unwrap_err();
    assert!(matches!(err, HttpError::Malformed(_)), "{err:?}");

    let (addr, _rx) = fake(Some(
        "HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort".to_string(),
    ));
    let err = http::request(addr, "GET", "/cut", &[], None, SHORT).unwrap_err();
    assert!(matches!(err, HttpError::Malformed(_)), "{err:?}");
}

#[test]
fn refused_connection_is_connect_error() {
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    // Windows reports a refused loopback connect after about 2 s (CR-225).
    #[cfg(windows)]
    let timeout = Duration::from_secs(5);
    #[cfg(not(windows))]
    let timeout = SHORT;
    let err = http::request(addr, "GET", "/", &[], None, timeout).unwrap_err();
    assert!(matches!(err, HttpError::Connect(_)), "{err:?}");
}

#[test]
fn extractor_reads_nested_values_and_rejects_bad_json() {
    let v = json::parse(
        " {\"a\":{\"b\":[-12, 3.5e2, \"\\u20b9 1\\n\"]},\"s\":\"153752\",\"items\":[]} ",
    )
    .unwrap();
    let b = v.get("a").and_then(|a| a.get("b")).unwrap();
    let Value::Array(b) = b else { panic!("{b:?}") };
    assert_eq!(b[0].as_i64(), Some(-12));
    assert_eq!(b[1], Value::Number("3.5e2".into()));
    assert_eq!(b[1].as_i64(), None);
    assert_eq!(b[2].as_str(), Some("\u{20b9} 1\n"));
    assert_eq!(v.get("s").and_then(Value::as_i64), Some(153_752));
    assert_eq!(v.items().unwrap().len(), 0);
    assert_eq!(v.get("missing"), None);

    for bad in [
        "",
        "{",
        "[1,]",
        "{\"a\" 1}",
        "tru",
        "\"x",
        "1 2",
        "{\"a\":01}",
    ] {
        assert!(json::parse(bad).is_err(), "{bad:?} should not parse");
    }
}

#[test]
fn quote_round_trips() {
    for s in [
        "plain",
        "q\"uote",
        "back\\slash",
        "line\nbreak\t",
        "@919800000101 ₹",
    ] {
        let q = json::quote(s);
        assert_eq!(json::parse(&q).unwrap().as_str(), Some(s), "{q}");
    }
}
