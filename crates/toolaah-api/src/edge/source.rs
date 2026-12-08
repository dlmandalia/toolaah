//! Source trust (CR-093, ADR-029 S-02): `X-Source: wa` needs the bridge bearer, checked through a
//! [`SourceAuth`] the app injects as a request extension; raw writes to the gate settings keys are
//! refused at the edge.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use axum::extract::Request;
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Router};
use serde_json::json;
use toolaah_ports::{Error, ErrorCode};

use super::Problem;

/// Bridge bearer check for `X-Source: wa` requests. Core-bin backs it with its `BridgeAuth`.
pub trait SourceAuth: Send + Sync {
    /// True when `token` is the bridge token.
    fn verify(&self, token: &str) -> bool;
}

/// Raw settings keys only the gated outbound routes may write; mirrors
/// `toolaah_settings::outbound_gate::{OUTBOUND_GATE_KEY, LKS_ALLOWLIST_KEY}` (toolaah-api does not
/// depend on `toolaah-settings`).
const GATED_KEYS: [&str; 2] = ["outbound_gate", "lks_jid_allowlist"];

/// The generic settings route prefix.
const SETTINGS_PREFIX: &str = "/v1/settings/";

/// Injects `auth` as an `Extension<Arc<dyn SourceAuth>>` on every route and fallback of `app`.
pub fn with_source_auth(app: Router, auth: Arc<dyn SourceAuth>) -> Router {
    app.layer(Extension(auth))
}

/// 403 problem+json; `errors.toml` has no 403 code, so the body has no `code`/`code_num`.
pub fn forbidden(detail: &'static str) -> Response {
    let body = json!({"title": "FORBIDDEN", "status": 403, "detail": detail});
    (
        StatusCode::FORBIDDEN,
        [(
            CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        )],
        body.to_string(),
    )
        .into_response()
}

/// `X-Source: wa` without a verified bearer is 401 / 1005; a non-read on a gated settings key is
/// 403. Everything else passes through untouched.
pub(super) async fn source_trust(req: Request, next: Next) -> Response {
    let wa = req
        .headers()
        .get_all("x-source")
        .iter()
        .any(|v| v.as_bytes() == b"wa");
    if wa {
        let auth = req.extensions().get::<Arc<dyn SourceAuth>>();
        let ok = match (auth, bearer(req.headers())) {
            (Some(auth), Some(token)) => auth.verify(token),
            _ => false,
        };
        if !ok {
            return Problem::from(Error::new(
                ErrorCode::Unauthorized,
                "bridge bearer missing or wrong",
            ))
            .into_response();
        }
    }
    if !matches!(*req.method(), Method::GET | Method::HEAD) && gated_key(req.uri().path()) {
        return forbidden("this settings key is written only through the gated outbound routes");
    }
    next.run(req).await
}

/// The `Authorization: Bearer <token>` token, as `routes::wa::require_bearer` parses it.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim())
        .filter(|token| !token.is_empty())
}

/// True when `path` is `/v1/settings/<k>` and the percent-decoded `<k>` is a gated key.
fn gated_key(path: &str) -> bool {
    let Some(key) = path.strip_prefix(SETTINGS_PREFIX) else {
        return false;
    };
    if key.contains('/') {
        return false;
    }
    let key = percent_decode(key.as_bytes());
    GATED_KEYS.iter().any(|k| k.as_bytes() == key.as_slice())
}

/// `%XX` decoded to its byte; a malformed escape stays as it is.
fn percent_decode(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let escaped = match (raw[i], raw.get(i + 1), raw.get(i + 2)) {
            (b'%', Some(&h), Some(&l)) => hex(h).zip(hex(l)).map(|(h, l)| h << 4 | l),
            _ => None,
        };
        match escaped {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(raw[i]);
                i += 1;
            }
        }
    }
    out
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_trust_gated_key_decodes_the_path() {
        assert!(gated_key("/v1/settings/outbound_gate"));
        assert!(gated_key("/v1/settings/lks%5Fjid%5fallowlist"));
        assert!(!gated_key("/v1/settings/lks-allowlist"));
        assert!(!gated_key("/v1/settings/outbound-gate/open"));
        assert!(!gated_key("/v1/settings/outbound_gatex"));
        assert!(!gated_key("/v1/other/outbound_gate"));
    }

    #[test]
    fn source_trust_percent_decode_keeps_malformed_escapes() {
        assert_eq!(percent_decode(b"a%2"), b"a%2");
        assert_eq!(percent_decode(b"%zz%41"), b"%zzA");
    }
}
