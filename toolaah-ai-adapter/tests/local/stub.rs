//! Loopback HTTP/1.1 stub of the llama.cpp server on `127.0.0.1:0`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

/// One raw request as the stub received it.
#[derive(Clone, Debug)]
pub struct Raw {
    pub request_line: String,
    /// Header (lower-case name, value) pairs in arrival order.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Reads one request: head up to the blank line, then `Content-Length` bytes.
async fn read_request(sock: &mut TcpStream) -> Option<Raw> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        let n = sock.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?.to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let len: usize = headers
        .iter()
        .find(|(n, _)| n == "content-length")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = sock.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    Some(Raw {
        request_line,
        headers,
        body,
    })
}

/// A stub that answers every connection with one fixed response.
pub struct Stub {
    pub addr: String,
    pub seen: Arc<Mutex<Vec<Raw>>>,
}

impl Stub {
    pub fn requests(&self) -> Vec<Raw> {
        self.seen.lock().map(|v| v.clone()).unwrap_or_default()
    }
}

/// Starts a stub replying `status` with `body` to every request.
pub async fn respond(status: u16, body: Vec<u8>) -> Stub {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr").to_string();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let log = Arc::clone(&log);
            let body = body.clone();
            tokio::spawn(async move {
                if let Some(raw) = read_request(&mut sock).await
                    && let Ok(mut v) = log.lock()
                {
                    v.push(raw);
                }
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                // The client may stop reading early (body cap); write errors are expected then.
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&body).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    Stub { addr, seen }
}

/// Starts a stub that reads one request and never answers. It sends `"request"`
/// once the request is in, then `"closed"` when its next read sees EOF or an error.
pub async fn hang() -> (String, mpsc::UnboundedReceiver<&'static str>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr").to_string();
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        if let Ok((mut sock, _)) = listener.accept().await {
            if read_request(&mut sock).await.is_some() {
                let _ = tx.send("request");
            }
            let mut b = [0u8; 64];
            if matches!(sock.read(&mut b).await, Ok(0) | Err(_)) {
                let _ = tx.send("closed");
            }
        }
    });
    (addr, rx)
}

/// Starts a listener that counts accepted connections and closes each at once.
pub async fn counting() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr").to_string();
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&accepted);
    tokio::spawn(async move {
        while listener.accept().await.is_ok() {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    (addr, accepted)
}

/// An address that was bound and then closed, so connecting is refused.
pub async fn refused() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr").to_string();
    drop(listener);
    addr
}
