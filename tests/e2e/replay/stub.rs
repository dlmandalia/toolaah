//! Client for the `toolaah-gowa-stub` test-control endpoints
//! (`toolaah-gowa-stub/README.md`): `GET /healthz`, `POST /test/webhook`,
//! `GET /test/sends`, `POST /test/reset`.

use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;

use serde_json::{Value, json};

use super::http::{self, HttpError};
use super::timing::parse_iso_utc_micros;

/// Every way a stub call fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StubError {
    Http(HttpError),
    /// Non-2xx from the stub itself, with its stable `code` if any.
    Status {
        status: u16,
        code: Option<String>,
    },
    /// The reply did not match the documented shape.
    Shape(String),
}

impl fmt::Display for StubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http(e) => write!(f, "gowa-stub: {e}"),
            Self::Status { status, code } => {
                write!(
                    f,
                    "gowa-stub returned {status} ({})",
                    code.as_deref().unwrap_or("-")
                )
            }
            Self::Shape(why) => write!(f, "gowa-stub reply shape: {why}"),
        }
    }
}

impl std::error::Error for StubError {}

impl From<HttpError> for StubError {
    fn from(e: HttpError) -> Self {
        Self::Http(e)
    }
}

/// `POST /test/webhook` result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookReply {
    /// The bridge's HTTP status for the delivered webhook.
    pub bridge_status: u16,
    /// t0 in microseconds since the epoch.
    pub t0_micros: i64,
}

/// One `GET /test/sends` record.
#[derive(Debug, Clone, PartialEq)]
pub struct SendRecord {
    pub seq: u64,
    /// `text` | `reaction` | `file`.
    pub kind: String,
    pub path: String,
    pub fields: Value,
    pub message_id: String,
    /// t7 in microseconds since the epoch.
    pub received_at_micros: i64,
}

impl SendRecord {
    fn field(&self, name: &str) -> Option<&str> {
        self.fields.get(name).and_then(Value::as_str)
    }

    /// Text body of a `text` send.
    pub fn message(&self) -> Option<&str> {
        self.field("message")
    }

    /// Emoji of a `reaction` send.
    pub fn emoji(&self) -> Option<&str> {
        self.field("emoji")
    }

    /// The message a reaction or reply points at.
    pub fn target_msg_id(&self) -> Option<&str> {
        match self.kind.as_str() {
            "reaction" => self.field("message_id"),
            _ => self.field("reply_message_id"),
        }
    }

    /// Digits of the `phone` field before any `@`.
    pub fn phone_digits(&self) -> String {
        digits(self.field("phone").unwrap_or(""))
    }
}

/// Digits of a phone or JID before the `@` (`919800000001@s.whatsapp.net`
/// -> `919800000001`).
pub fn digits(s: &str) -> String {
    s.split('@')
        .next()
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_digit)
        .collect()
}

/// Stub client.
#[derive(Debug, Clone, Copy)]
pub struct Stub {
    pub addr: SocketAddr,
    pub timeout: Duration,
}

impl Stub {
    pub fn new(addr: SocketAddr, timeout: Duration) -> Self {
        Self { addr, timeout }
    }

    fn check(resp: http::Response) -> Result<Value, StubError> {
        if !resp.is_success() {
            let code = resp
                .json()
                .ok()
                .and_then(|v| v.get("code").and_then(Value::as_str).map(str::to_string));
            return Err(StubError::Status {
                status: resp.status,
                code,
            });
        }
        resp.json()
            .map_err(|e| StubError::Shape(format!("not JSON: {e}")))
    }

    pub fn healthz(&self) -> Result<(), StubError> {
        let v = Self::check(http::get(self.addr, "/healthz", self.timeout)?)?;
        match v.get("status").and_then(Value::as_str) {
            Some("ok") => Ok(()),
            _ => Err(StubError::Shape("healthz status is not \"ok\"".into())),
        }
    }

    /// Empties the send log. `seq` keeps counting (README record shape).
    pub fn reset(&self) -> Result<(), StubError> {
        let v = Self::check(http::post_json(
            self.addr,
            "/test/reset",
            None,
            self.timeout,
        )?)?;
        match v.get("status").and_then(Value::as_str) {
            Some("reset") => Ok(()),
            _ => Err(StubError::Shape("reset status is not \"reset\"".into())),
        }
    }

    /// Delivers `payload` (a GOWA-shaped webhook object) to the bridge.
    pub fn webhook(&self, payload: &Value) -> Result<WebhookReply, StubError> {
        if !payload.is_object() {
            return Err(StubError::Shape(
                "webhook payload must be a JSON object".into(),
            ));
        }
        let body = json!({ "payload": payload });
        let v = Self::check(http::post_json(
            self.addr,
            "/test/webhook",
            Some(&body),
            self.timeout,
        )?)?;
        let bridge_status = v
            .get("bridge_status")
            .and_then(Value::as_u64)
            .and_then(|n| u16::try_from(n).ok())
            .ok_or_else(|| StubError::Shape("missing bridge_status".into()))?;
        let t0_micros = v
            .get("t0")
            .and_then(Value::as_str)
            .and_then(parse_iso_utc_micros)
            .ok_or_else(|| StubError::Shape("missing or bad t0".into()))?;
        Ok(WebhookReply {
            bridge_status,
            t0_micros,
        })
    }

    /// All records, arrival order.
    pub fn sends(&self) -> Result<Vec<SendRecord>, StubError> {
        let v = Self::check(http::get(self.addr, "/test/sends", self.timeout)?)?;
        let arr = v
            .as_array()
            .ok_or_else(|| StubError::Shape("sends is not an array".into()))?;
        arr.iter().map(parse_record).collect()
    }

    /// Records with `seq > after`.
    pub fn sends_after(&self, after: u64) -> Result<Vec<SendRecord>, StubError> {
        Ok(self
            .sends()?
            .into_iter()
            .filter(|r| r.seq > after)
            .collect())
    }

    /// Highest `seq` seen so far (0 when the log is empty).
    pub fn last_seq(&self) -> Result<u64, StubError> {
        Ok(self.sends()?.iter().map(|r| r.seq).max().unwrap_or(0))
    }
}

/// Parses one documented record.
pub fn parse_record(v: &Value) -> Result<SendRecord, StubError> {
    let s = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| StubError::Shape(format!("record missing {k}")))
    };
    Ok(SendRecord {
        seq: v
            .get("seq")
            .and_then(Value::as_u64)
            .ok_or_else(|| StubError::Shape("record missing seq".into()))?,
        kind: s("kind")?,
        path: s("path")?,
        fields: v
            .get("fields")
            .filter(|f| f.is_object())
            .cloned()
            .ok_or_else(|| StubError::Shape("record missing fields".into()))?,
        message_id: s("message_id")?,
        received_at_micros: parse_iso_utc_micros(&s("received_at")?)
            .ok_or_else(|| StubError::Shape("bad received_at".into()))?,
    })
}
