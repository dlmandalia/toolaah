//! Fake-clock control: `POST /v1/test/clock {set|advance}` on core and
//! bridge (03-hld-test.md §4; served only with feature `test-clock` and
//! role `test`).
//!
//! Body shape used here: exactly one of `{"advance_ms": <u64>}` or
//! `{"set": "<RFC 3339 UTC>"}`. The HLD names only `{set|advance}`; no
//! OpenAPI path exists for it yet, so this module is the single place to
//! adjust if the published contract differs.

use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;

use serde_json::{Value, json};

use super::http::{self, HttpError, Response};

pub const CLOCK_PATH: &str = "/v1/test/clock";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClockError {
    Http {
        target: &'static str,
        err: HttpError,
    },
    /// Non-2xx from a clock endpoint.
    Status {
        target: &'static str,
        status: u16,
        body: String,
    },
}

impl fmt::Display for ClockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http { target, err } => write!(f, "{target} {CLOCK_PATH}: {err}"),
            Self::Status {
                target,
                status,
                body,
            } => {
                write!(f, "{target} {CLOCK_PATH} returned {status}: {body}")
            }
        }
    }
}

impl std::error::Error for ClockError {}

/// Fake-clock control for core and bridge together, so both move in step.
#[derive(Debug, Clone, Copy)]
pub struct ClockControl {
    pub core: SocketAddr,
    pub bridge: SocketAddr,
    pub timeout: Duration,
}

impl ClockControl {
    pub fn new(core: SocketAddr, bridge: SocketAddr, timeout: Duration) -> Self {
        Self {
            core,
            bridge,
            timeout,
        }
    }

    /// Advance both clocks by `ms`.
    pub fn advance_ms(&self, ms: u64) -> Result<(), ClockError> {
        self.both(&json!({ "advance_ms": ms }))
    }

    /// Set both wall clocks to `rfc3339` (UTC).
    pub fn set(&self, rfc3339: &str) -> Result<(), ClockError> {
        self.both(&json!({ "set": rfc3339 }))
    }

    fn both(&self, body: &Value) -> Result<(), ClockError> {
        for (target, addr) in [
            ("toolaah-core", self.core),
            ("toolaah-wa-bridge", self.bridge),
        ] {
            let resp = raw(addr, target, body, self.timeout)?;
            if !resp.is_success() {
                return Err(ClockError::Status {
                    target,
                    status: resp.status,
                    body: truncate(&resp.text()),
                });
            }
        }
        Ok(())
    }
}

/// One raw clock request to one target; the status is the caller's to check.
pub fn raw(
    addr: SocketAddr,
    target: &'static str,
    body: &Value,
    timeout: Duration,
) -> Result<Response, ClockError> {
    http::post_json(addr, CLOCK_PATH, Some(body), timeout)
        .map_err(|err| ClockError::Http { target, err })
}

fn truncate(s: &str) -> String {
    s.chars().take(200).collect()
}
