//! llama.cpp server specifics, all in one place (U2.13 corrects them against
//! the real server): native `POST /completion` with `json_schema`
//! (03-hld-channels line 29; 04-lld/01-budgets-edge rows M29/M30).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Request path of the native completion endpoint.
pub(super) const PATH: &str = "/completion";
/// Token cap per call (04-lld/01-budgets-edge row M30).
const N_PREDICT: u32 = 128;
/// Deterministic sampling.
const TEMPERATURE: f64 = 0.0;
/// Reuse the KV cache for the shared prompt prefix.
const CACHE_PROMPT: bool = true;
/// `stop_type` value when generation hit `n_predict`.
const STOP_LIMIT: &str = "limit";

/// `POST /completion` body.
#[derive(Serialize)]
pub(super) struct CompletionRequest<'a> {
    prompt: &'a str,
    n_predict: u32,
    temperature: f64,
    json_schema: &'a Value,
    cache_prompt: bool,
}

impl<'a> CompletionRequest<'a> {
    pub(super) fn new(prompt: &'a str, json_schema: &'a Value) -> CompletionRequest<'a> {
        CompletionRequest {
            prompt,
            n_predict: N_PREDICT,
            temperature: TEMPERATURE,
            json_schema,
            cache_prompt: CACHE_PROMPT,
        }
    }
}

/// The fields read from a `POST /completion` reply; others are ignored.
#[derive(Deserialize)]
pub(super) struct CompletionResponse {
    pub(super) content: String,
    #[serde(default)]
    stop_type: Option<String>,
    /// Older servers report truncation with this bool instead of `stop_type`.
    #[serde(default)]
    stopped_limit: Option<bool>,
}

impl CompletionResponse {
    /// True when the output was cut off at `n_predict`.
    pub(super) fn truncated(&self) -> bool {
        self.stop_type.as_deref() == Some(STOP_LIMIT) || self.stopped_limit == Some(true)
    }
}
