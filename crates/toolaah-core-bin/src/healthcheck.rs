#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `toolaah-core-bin --healthcheck` (CR-214): the Compose healthcheck of the distroless core
//! image, which has no shell and no curl.
//!
//! [`run`] sends one `GET /readyz` to `127.0.0.1:8080` (`[http] port = 8080`) and exits 0 only
//! when the status line is `200`. Anything else exits 1 with one line
//! `toolaah-core-bin: healthcheck: <reason>` on stderr: `http status <code>`,
//! `connection refused`, `timed out` (1 s for the whole probe) or `malformed response`.
//! Std networking only; it opens no DB connection and reads no file or env.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// The probed address: core's `[http] port` on container loopback.
pub const ADDR: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 8080);
/// Time limit of the whole probe.
pub const TIMEOUT: Duration = Duration::from_secs(1);
/// Longest status line read before the response counts as malformed.
const MAX_LINE: usize = 1024;

/// The process entry of `--healthcheck`.
pub fn run() -> ExitCode {
    match probe(ADDR, TIMEOUT) {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("toolaah-core-bin: healthcheck: {reason}");
            ExitCode::from(1)
        }
    }
}

/// `Ok` when `GET /readyz` on `addr` answers status 200 within `timeout`; else the reason.
pub fn probe(addr: SocketAddr, timeout: Duration) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(request(addr, timeout));
    });
    match rx.recv_timeout(timeout) {
        Ok(res) => res,
        Err(_) => Err("timed out".to_string()),
    }
}

fn request(addr: SocketAddr, timeout: Duration) -> Result<(), String> {
    let mut stream = TcpStream::connect_timeout(&addr, timeout).map_err(io_reason)?;
    stream.set_read_timeout(Some(timeout)).map_err(io_reason)?;
    stream.set_write_timeout(Some(timeout)).map_err(io_reason)?;
    let req = format!("GET /readyz HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).map_err(io_reason)?;
    let mut line = Vec::new();
    let mut buf = [0u8; 256];
    while !line.windows(2).any(|w| w == b"\r\n") {
        if line.len() > MAX_LINE {
            return Err("malformed response".to_string());
        }
        match stream.read(&mut buf).map_err(io_reason)? {
            0 => break,
            n => line.extend_from_slice(&buf[..n]),
        }
    }
    status(&line)
}

/// The verdict of a response that starts with `head`.
fn status(head: &[u8]) -> Result<(), String> {
    let malformed = || "malformed response".to_string();
    let end = head
        .windows(2)
        .position(|w| w == b"\r\n")
        .ok_or_else(malformed)?;
    let line = std::str::from_utf8(&head[..end]).map_err(|_| malformed())?;
    let mut parts = line.split(' ');
    let version = parts.next().unwrap_or_default();
    let code = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/1.")
        || code.len() != 3
        || !code.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(malformed());
    }
    if code == "200" {
        Ok(())
    } else {
        Err(format!("http status {code}"))
    }
}

fn io_reason(e: std::io::Error) -> String {
    match e.kind() {
        ErrorKind::ConnectionRefused => "connection refused".to_string(),
        ErrorKind::TimedOut | ErrorKind::WouldBlock => "timed out".to_string(),
        kind => format!("io error: {kind}"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A one-connection server on a free loopback port that reads the request and, unless
    /// `reply` is `None`, writes `reply` and closes; with `None` it holds the connection open.
    fn serve(reply: Option<&'static [u8]>) -> SocketAddr {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let n = conn.read(&mut buf).unwrap();
            assert!(buf[..n].starts_with(b"GET /readyz HTTP/1.1\r\n"));
            match reply {
                Some(r) => {
                    let _ = conn.write_all(r);
                }
                None => thread::sleep(Duration::from_secs(3)),
            }
        });
        addr
    }

    #[test]
    fn healthcheck_200_is_ok() {
        let addr = serve(Some(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok"));
        assert_eq!(probe(addr, TIMEOUT), Ok(()));
    }

    #[test]
    fn healthcheck_503_fails() {
        let addr = serve(Some(
            b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\n\r\n",
        ));
        assert_eq!(probe(addr, TIMEOUT), Err("http status 503".to_string()));
    }

    #[test]
    #[allow(clippy::disallowed_methods)] // A wall-clock budget, not domain time.
    fn healthcheck_refused_fails() {
        let addr = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap();
        // Windows reports a refused loopback connect after about 2 s, past the 1 s `TIMEOUT`.
        assert_eq!(
            probe(addr, Duration::from_secs(5)),
            Err("connection refused".to_string())
        );
        let start = std::time::Instant::now();
        let res = probe(addr, TIMEOUT);
        assert!(start.elapsed() < Duration::from_secs(5), "{res:?}");
        assert!(
            res == Err("connection refused".to_string()) || res == Err("timed out".to_string()),
            "{res:?}"
        );
    }

    #[test]
    fn healthcheck_timeout_fails() {
        let addr = serve(None);
        assert_eq!(
            probe(addr, Duration::from_millis(200)),
            Err("timed out".to_string())
        );
    }

    #[test]
    fn healthcheck_garbage_fails() {
        let addr = serve(Some(b"garbage\r\n\r\n"));
        assert_eq!(probe(addr, TIMEOUT), Err("malformed response".to_string()));
        let addr = serve(Some(b""));
        assert_eq!(probe(addr, TIMEOUT), Err("malformed response".to_string()));
    }

    #[test]
    fn healthcheck_targets_core_readyz_on_loopback_8080() {
        assert_eq!(ADDR, "127.0.0.1:8080".parse::<SocketAddr>().unwrap());
        assert_eq!(TIMEOUT, Duration::from_secs(1));
    }
}
