//! ORDER: 70
//! U2.60: FR-162 Extra / Short Settlement text on the API path; a reject is 400 problem+json
//! 2029 `EXTRA_SHORT_SETTLEMENT_INVALID`, 0 event, 0 write (04-lld/11-delta-v057-api §3).
//!
//! `parse` is the M23 parser source compiled in place with `#[path]`: core-bin has no
//! `toolaah-wa-parse` dependency and adding one needs a CR. `check` is not on a route yet and this
//! file has no `wire` fn, so the U0.9 seed `wire` applies (evidence/U2.60/defects.md).

use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};

#[path = "../../../toolaah-wa-parse/src/extra_short_settlement/mod.rs"]
pub mod parse;

/// The RFC 9457 body of every 2029 reject; fixed, so it never echoes the input.
pub const PROBLEM_BODY: &str = concat!(
    r#"{"type":"urn:toolaah:err:EXTRA_SHORT_SETTLEMENT_INVALID","#,
    r#""title":"Invalid settlement text","status":400,"#,
    r#""code":"EXTRA_SHORT_SETTLEMENT_INVALID","code_num":2029,"#,
    r#""detail":"The text is not one of the three settlement templates."}"#
);

/// Parses `text`; a reject is the 400 problem+json response with `PROBLEM_BODY`.
#[allow(clippy::result_large_err)] // `Response` is the error the handler returns as is.
pub fn check(text: &str) -> Result<parse::ExtraShortSettlement<'_>, Response> {
    parse::parse_extra_short_settlement(text).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            [(CONTENT_TYPE, "application/problem+json")],
            PROBLEM_BODY,
        )
            .into_response()
    })
}
