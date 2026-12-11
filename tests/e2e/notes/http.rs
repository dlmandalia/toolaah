//! Std-only HTTP/1.1 client for the notes suite: one request per
//! connection (`Connection: close`), connect/read/write timeouts, and a
//! `Content-Length`, chunked or read-to-close body.

use std::fmt;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// Largest reply body read.
pub const MAX_BODY: usize = 8 * 1024 * 1024;

/// One HTTP reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// `Content-Type` header value, lower-cased; `None` when absent.
    pub content_type: Option<String>,
    pub body: String,
}

impl Response {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// `true` for an RFC 9457 `application/problem+json` reply.
    pub fn is_problem(&self) -> bool {
        self.content_type
            .as_deref()
            .is_some_and(|c| c.starts_with("application/problem+json"))
    }
}

/// Every way one request fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    /// Connect or I/O failed (refused, reset...).
    Connect(ErrorKind),
    /// The connect, write or read timed out.
    Timeout,
    /// The reply is not a well-formed HTTP/1.1 response.
    Malformed(String),
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect(kind) => write!(f, "connection failed: {kind}"),
            Self::Timeout => f.write_str("timed out"),
            Self::Malformed(why) => write!(f, "malformed HTTP reply: {why}"),
        }
    }
}

impl std::error::Error for HttpError {}

impl From<io::Error> for HttpError {
    fn from(err: io::Error) -> Self {
        match err.kind() {
            ErrorKind::TimedOut | ErrorKind::WouldBlock => Self::Timeout,
            kind => Self::Connect(kind),
        }
    }
}

/// Sends `method path` with `headers` and an optional JSON `body`.
pub fn request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, String)],
    body: Option<&str>,
    timeout: Duration,
) -> Result<Response, HttpError> {
    let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let body = body.unwrap_or("");
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    if method != "GET" {
        head += "Content-Type: application/json\r\n";
        head += &format!("Content-Length: {}\r\n", body.len());
    }
    for (name, value) in headers {
        head += &format!("{name}: {value}\r\n");
    }
    head += "\r\n";
    stream.write_all(head.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()?;

    let mut reader = BufReader::new(stream.take(MAX_BODY as u64 + 64 * 1024));
    let status_line = read_line(&mut reader)?;
    let status = status_code(&status_line)
        .ok_or_else(|| HttpError::Malformed(format!("status line {status_line:?}")))?;
    let mut content_type = None;
    let mut length = None;
    let mut chunked = false;
    loop {
        let line = read_line(&mut reader)?;
        if line.is_empty() {
            break;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| HttpError::Malformed(format!("header {line:?}")))?;
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        match name.as_str() {
            "content-type" => content_type = Some(value.to_ascii_lowercase()),
            "content-length" => {
                let n: usize = value
                    .parse()
                    .map_err(|_| HttpError::Malformed(format!("content-length {value:?}")))?;
                length = Some(n);
            }
            "transfer-encoding" => chunked = value.to_ascii_lowercase().contains("chunked"),
            _ => {}
        }
    }
    let raw = if chunked {
        read_chunked(&mut reader)?
    } else if let Some(n) = length {
        if n > MAX_BODY {
            return Err(HttpError::Malformed(format!("body of {n} bytes")));
        }
        let mut buf = vec![0; n];
        reader.read_exact(&mut buf).map_err(short_body)?;
        buf
    } else {
        let mut buf = Vec::new();
        reader.read_to_end(&mut buf)?;
        buf
    };
    let body = String::from_utf8(raw).map_err(|_| HttpError::Malformed("body not UTF-8".into()))?;
    Ok(Response {
        status,
        content_type,
        body,
    })
}

/// An early EOF inside a declared body is a malformed reply, not an I/O fault.
fn short_body(err: io::Error) -> HttpError {
    if err.kind() == ErrorKind::UnexpectedEof {
        HttpError::Malformed("body shorter than declared".into())
    } else {
        err.into()
    }
}

/// One CRLF-terminated line without its terminator; EOF is malformed.
fn read_line(reader: &mut impl BufRead) -> Result<String, HttpError> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Err(HttpError::Malformed("reply ended early".into()));
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn read_chunked(reader: &mut impl BufRead) -> Result<Vec<u8>, HttpError> {
    let mut out = Vec::new();
    loop {
        let line = read_line(reader)?;
        let size = line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size, 16)
            .map_err(|_| HttpError::Malformed(format!("chunk size {line:?}")))?;
        if size == 0 {
            // Trailers, then the blank line.
            while !read_line(reader)?.is_empty() {}
            return Ok(out);
        }
        if out.len() + size > MAX_BODY {
            return Err(HttpError::Malformed("chunked body too large".into()));
        }
        let start = out.len();
        out.resize(start + size, 0);
        reader.read_exact(&mut out[start..]).map_err(short_body)?;
        if !read_line(reader)?.is_empty() {
            return Err(HttpError::Malformed("chunk without CRLF".into()));
        }
    }
}

/// The code from a status line such as `HTTP/1.1 200 OK`.
fn status_code(line: &str) -> Option<u16> {
    let mut parts = line.split_whitespace();
    let version = parts.next()?;
    let code = parts.next()?;
    if !version.starts_with("HTTP/") || code.len() != 3 {
        return None;
    }
    code.parse().ok()
}
