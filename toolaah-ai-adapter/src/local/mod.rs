//! U1.78 `local` provider step: one call to the local llama.cpp server service
//! (03-hld-deploy) as the chain's backup (ADR-015, 04-lld/01-budgets-edge row M29).
//!
//! - Endpoint: native `POST /completion` with `json_schema`, temperature 0,
//!   `n_predict` 128 and `cache_prompt`. Every llama.cpp detail lives in `llama.rs`.
//! - Address (`host:port`) and the model name reported back come from the
//!   caller's `LocalConfig`; `LocalProvider` holds no default for either. The
//!   address defaults live in `addr.rs` (`select_addr`, CR-074). The binary's
//!   `LazyLocalStep` (`lazy.rs`, CR-083) calls it on the first `local` call; a
//!   chain without `local` never triggers it.
//! - The whole call races `Clock::sleep_until(deadline)`; the chain computes the
//!   deadline (04-lld/00-contracts-api §3). Losing the race drops the socket.
//! - Outcomes: `Ok` = 2xx, llama.cpp reply JSON, `content` is a JSON object and
//!   not cut off. `Limit` = 429/503. `Error` = connect/IO/protocol failure, other
//!   non-2xx, a 2xx body that is not reply JSON, or a body over 256 KiB.
//!   `Invalid` = non-object `content` or output cut off at `n_predict`.
//!   `Timeout` = the deadline passed. Schema checking is M30's.
//! - `LocalChainStep` runs this provider as a `chain::ChainProvider` step:
//!   the prompt is the filled `system + "\n\n" + user`, the schema the job's.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod addr;
mod config;
mod lazy;
#[cfg(test)]
mod live;
mod llama;
mod transport;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::Value;
use toolaah_ports::{AttemptOutcome, Clock, ExtractRequest, Mono};

use crate::chain::{self, CallFailure, CallFuture, CallOk, ChainProvider, PromptSource};
pub use addr::{
    ADDR_ENV, COMPOSE_ADDR, LocalAddrError, NATIVE_ADDR, compose_present, select_addr,
};
pub use config::{LocalConfigError, config_from_toml};
pub use lazy::{LazyLocalStep, Resolver};
pub(crate) use transport::exchange;
pub use transport::{
    HttpReply, HyperTransport, MAX_BODY, Transport, TransportError, TransportFuture,
};

/// Chain wire name of this step (paths/extract.yaml `chain[].provider`).
pub const PROVIDER: &str = "local";

/// Which side of the chain a provider sits on (mirrors U1.74's seam).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderKind {
    /// Hosted model.
    Cloud,
    /// The local llama.cpp server.
    Local,
}

/// Where the llama.cpp server is and which model name to report; set by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalConfig {
    /// `host:port` of the llama.cpp server.
    pub addr: String,
    /// Model name returned on success.
    pub model: String,
}

/// One extraction call: the filled prompt and the job's JSON schema (both from M30).
#[derive(Clone)]
pub struct LocalRequest {
    /// Filled prompt text, input included.
    pub prompt: String,
    /// The job's output schema, sent as `json_schema`.
    pub json_schema: Value,
}

impl fmt::Debug for LocalRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalRequest")
            .field("prompt_len", &self.prompt.len())
            .finish_non_exhaustive()
    }
}

/// Why the step failed; text-free by design.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The deadline passed first.
    Timeout,
    /// The server is overloaded or loading (429/503).
    Limit,
    /// Transport, status or reply-format failure.
    Error,
    /// The model output is not a whole JSON object.
    Invalid,
}

impl Failure {
    /// The contract outcome (paths/extract.yaml `attempts[].outcome`).
    pub fn outcome(self) -> AttemptOutcome {
        match self {
            Failure::Timeout => AttemptOutcome::Timeout,
            Failure::Limit => AttemptOutcome::Limit,
            Failure::Error => AttemptOutcome::Error,
            Failure::Invalid => AttemptOutcome::Invalid,
        }
    }
}

/// What the step produced.
#[derive(Clone, PartialEq, Eq)]
pub enum LocalResult {
    /// The model's JSON object text and the configured model name.
    Ok {
        /// Trimmed `content`, a JSON object.
        json: String,
        /// `LocalConfig::model`.
        model: String,
    },
    /// A typed failure.
    Failed(Failure),
}

impl LocalResult {
    /// The contract outcome of this result.
    pub fn outcome(&self) -> AttemptOutcome {
        match self {
            LocalResult::Ok { .. } => AttemptOutcome::Ok,
            LocalResult::Failed(f) => f.outcome(),
        }
    }
}

impl fmt::Debug for LocalResult {
    // Model output never reaches Debug text.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LocalResult::Ok { json, model } => f
                .debug_struct("Ok")
                .field("json_len", &json.len())
                .field("model", model)
                .finish(),
            LocalResult::Failed(x) => f.debug_tuple("Failed").field(x).finish(),
        }
    }
}

/// The step's result and its elapsed monotonic milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalStep {
    /// Success or failure.
    pub result: LocalResult,
    /// Monotonic time from entry to return, saturated into `u32`.
    pub ms: u32,
}

/// Boxed `Send` future of one step (`async-trait` is a dev-dependency only).
pub type StepFuture = Pin<Box<dyn Future<Output = LocalStep> + Send>>;

/// The local provider: stateless, so calls are independent and nothing is kept.
#[derive(Clone)]
pub struct LocalProvider {
    cfg: Arc<LocalConfig>,
    clock: Arc<dyn Clock>,
    transport: Arc<dyn Transport>,
}

impl LocalProvider {
    /// A provider using the real `hyper` transport.
    pub fn new(cfg: LocalConfig, clock: Arc<dyn Clock>) -> LocalProvider {
        LocalProvider::with_transport(cfg, clock, Arc::new(HyperTransport))
    }

    /// A provider using `transport` (tests pass a fake).
    pub fn with_transport(
        cfg: LocalConfig,
        clock: Arc<dyn Clock>,
        transport: Arc<dyn Transport>,
    ) -> LocalProvider {
        LocalProvider {
            cfg: Arc::new(cfg),
            clock,
            transport,
        }
    }

    /// Always `ProviderKind::Local`.
    pub fn kind(&self) -> ProviderKind {
        ProviderKind::Local
    }

    /// Runs one step that ends by `deadline`. A deadline at or before now
    /// returns `Timeout` without connecting.
    pub fn call(&self, req: LocalRequest, deadline: Mono) -> StepFuture {
        let clock = Arc::clone(&self.clock);
        let start = clock.monotonic();
        if deadline <= start {
            return Box::pin(std::future::ready(LocalStep {
                result: LocalResult::Failed(Failure::Timeout),
                ms: 0,
            }));
        }
        let body = serde_json::to_vec(&llama::CompletionRequest::new(
            &req.prompt,
            &req.json_schema,
        ));
        let work = body.map(|b| self.transport.post(&self.cfg.addr, b));
        let cfg = Arc::clone(&self.cfg);
        Box::pin(async move {
            let result = match work {
                Err(_) => LocalResult::Failed(Failure::Error),
                Ok(work) => {
                    let sleep = clock.sleep_until(deadline);
                    tokio::select! {
                        biased;
                        r = work => classify(r, &cfg.model),
                        _ = sleep => LocalResult::Failed(Failure::Timeout),
                    }
                }
            };
            let elapsed = clock
                .monotonic()
                .as_duration()
                .saturating_sub(start.as_duration());
            LocalStep {
                result,
                ms: u32::try_from(elapsed.as_millis()).unwrap_or(u32::MAX),
            }
        })
    }
}

/// Maps one transport result onto the step's outcome.
fn classify(reply: Result<HttpReply, TransportError>, model: &str) -> LocalResult {
    let failed = LocalResult::Failed;
    let Ok(reply) = reply else {
        return failed(Failure::Error);
    };
    match reply.status {
        429 | 503 => return failed(Failure::Limit),
        200..=299 => {}
        _ => return failed(Failure::Error),
    }
    if reply.body.len() > MAX_BODY {
        return failed(Failure::Error);
    }
    let Ok(resp) = serde_json::from_slice::<llama::CompletionResponse>(&reply.body) else {
        return failed(Failure::Error);
    };
    if resp.truncated() {
        return failed(Failure::Invalid);
    }
    let content = resp.content.trim();
    match serde_json::from_str::<Value>(content) {
        Ok(Value::Object(_)) => LocalResult::Ok {
            json: content.to_string(),
            model: model.to_string(),
        },
        _ => failed(Failure::Invalid),
    }
}

/// The local provider as a chain step, with its prompts.
#[derive(Clone)]
pub struct LocalChainStep {
    provider: LocalProvider,
    prompts: Arc<dyn PromptSource>,
}

impl LocalChainStep {
    /// A step that fills prompts from `prompts` and calls `provider`.
    pub fn new(provider: LocalProvider, prompts: Arc<dyn PromptSource>) -> LocalChainStep {
        LocalChainStep { provider, prompts }
    }
}

impl ChainProvider for LocalChainStep {
    fn kind(&self) -> chain::ProviderKind {
        chain::ProviderKind::Local
    }

    fn call(&self, req: &ExtractRequest, deadline: Mono) -> CallFuture {
        let Some(filled) = self.prompts.fill(req) else {
            return Box::pin(std::future::ready(Err(CallFailure::Error)));
        };
        let step = self.provider.call(
            LocalRequest {
                prompt: format!("{}\n\n{}", filled.system, filled.user),
                json_schema: filled.schema,
            },
            deadline,
        );
        Box::pin(async move {
            match step.await.result {
                LocalResult::Ok { json, model } => Ok(CallOk { json, model }),
                LocalResult::Failed(f) => Err(CallFailure::from_outcome(f.outcome())),
            }
        })
    }
}
