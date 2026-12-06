//! ORDER: 75
//! U2.63: the FR-163 `net_fix` reply on the API path; a reject is 400 problem+json 2032
//! `NET_FIX_INVALID` with the fixed help text, before any claim or transaction
//! (04-lld/12-delta-v061-api.md §1, §5; 12-delta-v061-txn2.md §2).
//!
//! `parse` is the M23 parser source compiled in place with `#[path]`: core-bin has no
//! `toolaah-wa-parse` dependency and adding one needs a CR. `check` is not on a route yet and this
//! file has no `wire` fn, so the U0.9 seed `wire` applies (evidence/U2.63/defects.md).

use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};

#[path = "../../../toolaah-wa-parse/src/net_fix/mod.rs"]
pub mod parse;

/// The RFC 9457 body of every 2032 reject; fixed, so it never echoes the input. `detail` is
/// `parse::HELP_TEXT`.
pub const PROBLEM_BODY: &str = concat!(
    r#"{"type":"urn:toolaah:err:NET_FIX_INVALID","#,
    r#""title":"Invalid fix reply","status":400,"#,
    r#""code":"NET_FIX_INVALID","code_num":2032,"#,
    r#""detail":"Reply to the ask with the MCX rate and the premium in rupees, e.g. \"1,52,000 500\"."}"#
);

/// Parses `text`; a reject is the 400 problem+json response with `PROBLEM_BODY`.
#[allow(clippy::result_large_err)] // `Response` is the error the handler returns as is.
pub fn check(text: &str) -> Result<parse::NetFix, Response> {
    parse::parse_net_fix(text).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            [(CONTENT_TYPE, "application/problem+json")],
            PROBLEM_BODY,
        )
            .into_response()
    })
}
