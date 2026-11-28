//! Fake `AiAdapter` port and a raw HTTP/1.1 client for the `/v1/extract` router.

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use toolaah_ports::{AiAdapter, Error, ExtractRequest, ExtractResponse};

/// Records every request it receives and returns one scripted result.
pub struct FakePort {
    calls: Mutex<Vec<ExtractRequest>>,
    reply: Result<ExtractResponse, Error>,
}

impl FakePort {
    pub fn new(reply: Result<ExtractResponse, Error>) -> Arc<FakePort> {
        Arc::new(FakePort {
            calls: Mutex::new(Vec::new()),
            reply,
        })
    }

    pub fn calls(&self) -> Vec<ExtractRequest> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[async_trait]
impl AiAdapter for FakePort {
    async fn extract(&self, req: ExtractRequest) -> Result<ExtractResponse, Error> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(req);
        self.reply.clone()
    }
}

/// One parsed HTTP response.
pub struct Reply {
    pub status: u16,
    pub content_type: String,
    pub body: Value,
}

/// Serves `router(port)` on a loopback port and sends one `POST /v1/extract`.
pub async fn post(port: Arc<FakePort>, body: &[u8]) -> Reply {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let app = toolaah_ai_adapter::http::router(port);
    let server = tokio::spawn(async move { axum::serve(listener, app).await });

    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let head = format!(
        "POST /v1/extract HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let mut req = head.into_bytes();
    req.extend_from_slice(body);
    // The server may answer an over-size body before reading all of it, so a
    // failed write is not an error here; the response is what the test checks.
    let _ = stream.write_all(&req).await;
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw).await;
    server.abort();
    parse(&raw)
}

fn parse(raw: &[u8]) -> Reply {
    let text = String::from_utf8_lossy(raw);
    let (head, body) = text.split_once("\r\n\r\n").expect("no header end");
    let mut lines = head.lines();
    let status_line = lines.next().expect("no status line");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .expect("bad status line");
    let content_type = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.trim().to_owned())
        .unwrap_or_default();
    let body = serde_json::from_str(body).unwrap_or(Value::Null);
    Reply {
        status,
        content_type,
        body,
    }
}
