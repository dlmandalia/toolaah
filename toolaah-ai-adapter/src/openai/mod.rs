#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! U1.76 (M29): the OpenAI provider step, model `gpt-6-luna` (M4 locked).
//!
//! One Responses API request with strict `json_schema` output (ADR-015),
//! mapped to an `AttemptOutcome`. The HTTP call goes through [`Transport`];
//! the deadline is raced on the injected `Clock`. The key is read from the
//! `site.toml` secret path on every call and only ever sent as the
//! `Authorization` header (NFR-6, 03-hld-deploy line 21).
//!
//! `OpenAiChainStep` runs the provider as a `chain::ChainProvider` step with
//! the job's filled prompt. `PlainHttpTransport` is the real transport; it
//! sends plain HTTP to loopback only, so [`ENDPOINT`] (https) is refused
//! until a TLS client lands (evidence/CR-054/defects.md).

mod plain;

use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::{Map, Value, json};
use toolaah_ports::{AttemptOutcome, Clock, ExtractRequest, Mono};

use crate::chain::{CallFailure, CallFuture, CallOk, ChainProvider, PromptSource, ProviderKind};
pub use plain::PlainHttpTransport;

/// Provider id reported in `attempts[].provider` (02-prd line 5).
pub const PROVIDER_ID: &str = "openai:gpt-6-luna";
/// The locked model; never read from input or config (02-prd line 5).
pub const MODEL: &str = "gpt-6-luna";
/// Responses API endpoint (ADR-015).
pub const ENDPOINT: &str = "https://api.openai.com/v1/responses";
/// Reply buffer cap (04-lld/01-budgets-edge row M29).
pub const MAX_REPLY_BYTES: usize = 256 * 1024;

/// What one step call extracts: the prompt, the strict schema and the
/// leftover text. Nothing about the claim, chain, site or host (NFR-6).
#[derive(Clone, Debug)]
pub struct StepInput {
    /// System prompt text.
    pub prompt: String,
    /// `text.format.name` sent with the schema.
    pub schema_name: String,
    /// Strict JSON schema; its top-level `required` keys are checked on reply.
    pub schema: Value,
    /// `ExtractRequest.input`, JSON object text.
    pub input: String,
    /// `ExtractRequest.ctx`, JSON object text.
    pub ctx: String,
}

/// A successful step: the model's JSON object text and the locked model name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepOk {
    /// The `output_text` JSON object, as returned.
    pub json: String,
    /// Always [`MODEL`].
    pub model: &'static str,
}

/// One HTTPS `POST` for the transport to send.
#[derive(Clone)]
pub struct OutgoingRequest {
    /// Target URL; always [`ENDPOINT`].
    pub url: String,
    /// Header name and value pairs.
    pub headers: Vec<(String, String)>,
    /// JSON request body.
    pub body: Vec<u8>,
    /// The transport must stop reading past this many reply bytes.
    pub max_reply_bytes: usize,
}

impl fmt::Debug for OutgoingRequest {
    /// Prints every header but redacts the `Authorization` value.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(n, v)| {
                if n.eq_ignore_ascii_case("authorization") {
                    (n.as_str(), "<redacted>")
                } else {
                    (n.as_str(), v.as_str())
                }
            })
            .collect();
        f.debug_struct("OutgoingRequest")
            .field("url", &self.url)
            .field("headers", &headers)
            .field("body_len", &self.body.len())
            .field("max_reply_bytes", &self.max_reply_bytes)
            .finish()
    }
}

/// The transport's reply: HTTP status and body bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    /// HTTP status code.
    pub status: u16,
    /// Reply body, at most `max_reply_bytes` long.
    pub body: Vec<u8>,
}

/// Why the transport produced no reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportError {
    /// Could not connect (DNS, TCP or TLS).
    Connect,
    /// The connection failed mid-request or mid-reply.
    Io,
    /// The reply ran past `max_reply_bytes`.
    TooLarge,
}

/// The transport's future, boxed by hand (`async-trait` is dev-only).
pub type TransportFuture = Pin<Box<dyn Future<Output = Result<Reply, TransportError>> + Send>>;

/// Sends one HTTPS `POST`. Dropping the future cancels the request.
pub trait Transport: Send + Sync {
    /// Sends `req` and resolves to the reply or a transport error.
    fn send(&self, req: OutgoingRequest) -> TransportFuture;
}

/// Provider config from `site.toml`.
#[derive(Clone, Debug)]
pub struct OpenAiConfig {
    /// Path of the mounted `openai_key` secret (03-hld-deploy line 21).
    pub key_file: PathBuf,
}

/// The API key; `Debug` never shows it.
struct ApiKey(String);

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// The OpenAI chain step. Stateless: every call reads the key afresh.
pub struct OpenAiProvider {
    transport: Arc<dyn Transport>,
    clock: Arc<dyn Clock>,
    config: OpenAiConfig,
}

impl fmt::Debug for OpenAiProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenAiProvider")
            .field("provider", &PROVIDER_ID)
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl OpenAiProvider {
    /// Builds the step from its transport, clock and config.
    pub fn new(
        transport: Arc<dyn Transport>,
        clock: Arc<dyn Clock>,
        config: OpenAiConfig,
    ) -> OpenAiProvider {
        OpenAiProvider {
            transport,
            clock,
            config,
        }
    }

    /// Runs one attempt. The failure is `Limit`, `Timeout`, `Invalid` or
    /// `Error`; there are no retries.
    pub async fn call(&self, input: &StepInput, deadline: Mono) -> Result<StepOk, AttemptOutcome> {
        if self.clock.monotonic() >= deadline {
            return Err(AttemptOutcome::Timeout);
        }
        let key = self.read_key().ok_or(AttemptOutcome::Error)?;
        let body = request_body(input).ok_or(AttemptOutcome::Error)?;
        let req = OutgoingRequest {
            url: ENDPOINT.to_owned(),
            headers: vec![
                ("Authorization".to_owned(), format!("Bearer {}", key.0)),
                ("Content-Type".to_owned(), "application/json".to_owned()),
            ],
            body,
            max_reply_bytes: MAX_REPLY_BYTES,
        };
        drop(key);
        let send = self.transport.send(req);
        let sleep = self.clock.sleep_until(deadline);
        let reply = tokio::select! {
            r = send => r,
            () = sleep => return Err(AttemptOutcome::Timeout),
        };
        map_reply(reply, &input.schema)
    }

    /// Reads and trims the key file; `None` when missing, unreadable or empty.
    fn read_key(&self) -> Option<ApiKey> {
        let text = std::fs::read_to_string(&self.config.key_file).ok()?;
        let key = text.trim();
        if key.is_empty() {
            return None;
        }
        Some(ApiKey(key.to_owned()))
    }
}

/// The OpenAI provider as a chain step, with its prompts.
#[derive(Clone)]
pub struct OpenAiChainStep {
    provider: Arc<OpenAiProvider>,
    prompts: Arc<dyn PromptSource>,
}

impl OpenAiChainStep {
    /// A step that fills prompts from `prompts` and calls `provider`.
    pub fn new(provider: Arc<OpenAiProvider>, prompts: Arc<dyn PromptSource>) -> OpenAiChainStep {
        OpenAiChainStep { provider, prompts }
    }
}

impl ChainProvider for OpenAiChainStep {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Cloud
    }

    fn call(&self, req: &ExtractRequest, deadline: Mono) -> CallFuture {
        let Some(filled) = self.prompts.fill(req) else {
            return Box::pin(std::future::ready(Err(CallFailure::Error)));
        };
        let input = StepInput {
            prompt: filled.system,
            schema_name: filled.schema_name,
            schema: filled.schema,
            input: req.input.clone(),
            ctx: req.ctx.clone(),
        };
        let provider = Arc::clone(&self.provider);
        Box::pin(async move {
            provider
                .call(&input, deadline)
                .await
                .map(|ok| CallOk {
                    json: ok.json,
                    model: ok.model.to_owned(),
                })
                .map_err(CallFailure::from_outcome)
        })
    }
}

/// The request body: exactly `model`, `input`, `text`, `temperature`, `store`.
/// `None` when `input` or `ctx` is not a JSON object.
fn request_body(input: &StepInput) -> Option<Vec<u8>> {
    let leftover = serde_json::from_str::<Map<String, Value>>(&input.input).ok()?;
    let ctx = serde_json::from_str::<Map<String, Value>>(&input.ctx).ok()?;
    let user = json!({ "input": leftover, "ctx": ctx }).to_string();
    let body = json!({
        "model": MODEL,
        "input": [
            { "role": "system", "content": input.prompt },
            { "role": "user", "content": user }
        ],
        "text": {
            "format": {
                "type": "json_schema",
                "name": input.schema_name,
                "schema": input.schema,
                "strict": true
            }
        },
        "temperature": 0,
        "store": false
    });
    serde_json::to_vec(&body).ok()
}

/// Maps a transport result to the step result (spec Requirement 10).
fn map_reply(
    reply: Result<Reply, TransportError>,
    schema: &Value,
) -> Result<StepOk, AttemptOutcome> {
    let reply = reply.map_err(|_| AttemptOutcome::Error)?;
    if reply.body.len() > MAX_REPLY_BYTES {
        return Err(AttemptOutcome::Error);
    }
    if !(200..300).contains(&reply.status) {
        return Err(failure_status(reply.status, &reply.body));
    }
    let body: Value = serde_json::from_slice(&reply.body).map_err(|_| AttemptOutcome::Error)?;
    match body.get("status").and_then(Value::as_str) {
        Some("completed") => {}
        Some("incomplete") => return Err(AttemptOutcome::Invalid),
        _ => return Err(AttemptOutcome::Error),
    }
    let messages: Vec<&Value> = body
        .get("output")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|i| i.get("type").and_then(Value::as_str) == Some("message"))
                .collect()
        })
        .unwrap_or_default();
    let content = |m: &Value| -> Vec<Value> {
        m.get("content")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let refused = messages
        .iter()
        .flat_map(|m| content(m))
        .any(|c| c.get("type").and_then(Value::as_str) == Some("refusal"));
    if refused {
        return Err(AttemptOutcome::Invalid);
    }
    let text = messages
        .first()
        .map(|m| content(m))
        .unwrap_or_default()
        .into_iter()
        .find(|c| c.get("type").and_then(Value::as_str) == Some("output_text"))
        .and_then(|c| c.get("text").and_then(Value::as_str).map(str::to_owned))
        .ok_or(AttemptOutcome::Invalid)?;
    let object =
        serde_json::from_str::<Map<String, Value>>(&text).map_err(|_| AttemptOutcome::Invalid)?;
    let required = schema
        .get("required")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let complete = required
        .iter()
        .filter_map(Value::as_str)
        .all(|k| object.contains_key(k));
    if !complete {
        return Err(AttemptOutcome::Invalid);
    }
    Ok(StepOk {
        json: text,
        model: MODEL,
    })
}

/// A non-2xx status: `Limit` for 429 or a quota/rate-limit error code,
/// otherwise `Error`.
fn failure_status(status: u16, body: &[u8]) -> AttemptOutcome {
    if status == 429 {
        return AttemptOutcome::Limit;
    }
    let limited = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|b| b.get("error").cloned())
        .is_some_and(|e| {
            ["code", "type"].iter().any(|f| {
                matches!(
                    e.get(*f).and_then(Value::as_str),
                    Some("rate_limit_exceeded" | "insufficient_quota")
                )
            })
        });
    if limited {
        AttemptOutcome::Limit
    } else {
        AttemptOutcome::Error
    }
}
