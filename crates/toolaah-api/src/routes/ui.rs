//! Built UI static files (CR-207): the `toolaah-ui` production build served from one directory,
//! outside `/v1` and outside the edge stack. `router::router_with_ui` opens the directory once
//! (canonicalised, must be a directory) and sends every non-`/v1` path here.
//!
//! - Only GET and HEAD; any other method is 405 with `Allow: GET, HEAD` and no file is read.
//!   HEAD answers the same status and headers as GET, with no body.
//! - The path is percent-decoded segment by segment; a raw `\`, a bad escape, a non-UTF-8
//!   segment, a `.` or `..` segment, or a segment holding `/`, `\`, NUL or `:` is 400.
//! - The joined candidate is canonicalised and must still start with the canonical root before
//!   any read; one outside it (a symlink pointing out, say) is 404.
//! - `/` and any missing path outside `/assets/` answer `index.html` (client routes); a missing
//!   `/assets/` path is 404, as is a missing `index.html`.
//! - `Content-Type` comes from the file extension (`application/octet-stream` when unknown);
//!   every answer carries `X-Content-Type-Options: nosniff`.
//!
//! The directory is fixed in code ([`DEFAULT_UI_DIR`]); no env var or settings file (ADR-014).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::extract::Request;
use axum::http::header::{ALLOW, CONTENT_LENGTH, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::response::Response;

/// Where the core image puts the `toolaah-ui` build (`deploy/images/toolaah-core/Dockerfile`).
pub const DEFAULT_UI_DIR: &str = "/usr/local/share/toolaah-ui";

/// The prefix whose missing paths are 404 rather than `index.html`.
const ASSETS: &str = "assets";
/// The app entry page, for `/` and client routes.
const INDEX: &str = "index.html";

/// The static root, canonicalised when the router is built.
#[derive(Clone, Debug)]
pub struct UiDir {
    root: PathBuf,
}

impl UiDir {
    /// `dir` canonicalised, or `None` when it is missing or not a directory.
    pub fn open(dir: &Path) -> Option<UiDir> {
        let root = std::fs::canonicalize(dir).ok()?;
        root.is_dir().then_some(UiDir { root })
    }

    /// Answers one non-`/v1` request from the static root.
    pub async fn serve(&self, req: Request) -> Response {
        let head = req.method() == Method::HEAD;
        if !head && req.method() != Method::GET {
            let mut res = empty(StatusCode::METHOD_NOT_ALLOWED);
            res.headers_mut()
                .insert(ALLOW, HeaderValue::from_static("GET, HEAD"));
            return res;
        }
        let Some(mut segments) = segments(req.uri().path()) else {
            return empty(StatusCode::BAD_REQUEST);
        };
        if segments.is_empty() {
            segments.push(INDEX.to_string());
        }
        let file = match self.resolve(&segments).await {
            Lookup::Found(path) => Some(path),
            Lookup::Outside => None,
            Lookup::Missing if segments.first().map(String::as_str) == Some(ASSETS) => None,
            Lookup::Missing => match self.resolve(&[INDEX.to_string()]).await {
                Lookup::Found(path) => Some(path),
                Lookup::Outside | Lookup::Missing => None,
            },
        };
        match file {
            Some(path) => send(&path, head).await,
            None => empty(StatusCode::NOT_FOUND),
        }
    }

    /// The canonical regular file `segments` names under the root.
    async fn resolve(&self, segments: &[String]) -> Lookup {
        let candidate = segments
            .iter()
            .fold(self.root.clone(), |path, seg| path.join(seg));
        let Ok(path) = tokio::fs::canonicalize(&candidate).await else {
            return Lookup::Missing;
        };
        if !path.starts_with(&self.root) {
            return Lookup::Outside;
        }
        match tokio::fs::metadata(&path).await {
            Ok(meta) if meta.is_file() => Lookup::Found(path),
            _ => Lookup::Missing,
        }
    }
}

enum Lookup {
    Found(PathBuf),
    /// Resolves outside the root: 404, never `index.html`.
    Outside,
    Missing,
}

/// The decoded, non-empty segments of `path`, or `None` when the path is unsafe (400).
fn segments(path: &str) -> Option<Vec<String>> {
    if path.contains('\\') {
        return None;
    }
    let mut out = Vec::new();
    for raw in path.split('/').filter(|s| !s.is_empty()) {
        let seg = decode(raw)?;
        if seg == "." || seg == ".." || seg.contains(['/', '\\', '\0', ':']) {
            return None;
        }
        out.push(seg);
    }
    Some(out)
}

/// Percent-decodes one segment; `None` on a bad escape or non-UTF-8 bytes.
fn decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            out.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// 200 with the file at `path`; the body is dropped for HEAD. An unreadable file is 404.
async fn send(path: &Path, head: bool) -> Response {
    let Ok(bytes) = tokio::fs::read(path).await else {
        return empty(StatusCode::NOT_FOUND);
    };
    let len = HeaderValue::from(bytes.len());
    let mut res = Response::new(if head {
        Body::empty()
    } else {
        Body::from(bytes)
    });
    let headers = res.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type(path)));
    headers.insert(CONTENT_LENGTH, len);
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    res
}

/// A bodiless answer with `nosniff`.
fn empty(status: StatusCode) -> Response {
    let mut res = Response::new(Body::empty());
    *res.status_mut() = status;
    res.headers_mut()
        .insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    res
}

/// `Content-Type` by file extension.
fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("json" | "map") => "application/json",
        Some("woff2") => "font/woff2",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
