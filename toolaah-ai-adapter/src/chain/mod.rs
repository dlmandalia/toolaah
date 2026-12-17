#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1, so result_large_err fires on every
// `Result<_, Error>` helper (ports README); it is allowed in this module only.
#![allow(clippy::result_large_err)]
//! U1.74 (M29): the provider chain behind `AiAdapter::extract`.
//!
//! Steps run in `chain[]` order until one returns `ok`. Cloud steps share one
//! `cloud_window_ms` window that opens at the first cloud step; each gets
//! `min(cap_ms, window left)` and is `skipped` when less than 1.0 s is left.
//! The one local step runs last on its own `local_deadline_ms`
//! (04-lld/00-contracts-api §3, 04-lld/01-budgets-edge row M29, FR-120).
//! Every deadline is raced on the injected `Clock`.
//!
//! Permits and fence (U1.75, ADR-015 N1): before each non-skipped step the
//! adapter calls `Permits::acquire` (cloud pool 2, local pool 1) for the
//! request's `claim_key` and `attempt_id`. The wait counts against the step's
//! deadline, and the provider starts only after a grant. `busy` records the
//! step and moves on; `fenced` (a higher `attempt_id` holds the claim) starts
//! no provider and ends the chain `exhausted`. A grant superseded mid-call
//! drops the provider future (closing its socket or killing its process tree)
//! and also ends `fenced`. The grant is released as soon as its step ends.
//! `queue_ms` is the sum of every permit wait. The permits and the fence are
//! the only state kept between calls.
//!
//! Prompts (M30 fill, in the adapter): a `PromptSource` turns a request into
//! its system prompt, filled user prompt and schema; `FilePrompts` reads them
//! from `prompts/<job dir>/<prompt_ver>/`.
//!
//! Role gate (CR-171, 03-hld-test §3): a chain with a `mock` entry is refused
//! with `mock::check_chain_role`'s text before any provider is resolved, unless
//! the runner was built `with_test_role(true)`.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value};
use toolaah_ports::{
    AiAdapter, AttemptOutcome, ChainStep, Clock, Error, ErrorCode, ExtractAttempt, ExtractRequest,
    ExtractResponse, ExtractStatus, Mono,
};

use crate::mock;
use crate::permits::{PermitClass, Permits};

/// Most steps a chain may have (paths/extract.yaml `chain` maxItems).
pub const MAX_STEPS: usize = 4;

/// A cloud step with less than this left in the window is skipped (04-lld/00-contracts-api §3).
pub const MIN_CLOUD_LEFT: Duration = Duration::from_millis(1000);

/// Whether a provider spends the shared cloud window or the local deadline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    /// Shares `cloud_window_ms` with the other cloud steps.
    Cloud,
    /// Runs after every cloud step, on `local_deadline_ms`.
    Local,
}

/// A provider's output for a step that succeeded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallOk {
    /// Output as JSON object text.
    pub json: String,
    /// Model that produced it.
    pub model: String,
}

/// Why a provider step failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CallFailure {
    /// `timeout`.
    Timeout,
    /// `limit`.
    Limit,
    /// `error`.
    Error,
    /// `invalid`.
    Invalid,
}

impl CallFailure {
    /// The `attempts[].outcome` this failure is recorded as.
    pub fn outcome(self) -> AttemptOutcome {
        match self {
            CallFailure::Timeout => AttemptOutcome::Timeout,
            CallFailure::Limit => AttemptOutcome::Limit,
            CallFailure::Error => AttemptOutcome::Error,
            CallFailure::Invalid => AttemptOutcome::Invalid,
        }
    }

    /// The failure for a provider's failed `outcome`; anything that is not
    /// `timeout`, `limit` or `invalid` is `error`.
    pub fn from_outcome(outcome: AttemptOutcome) -> CallFailure {
        match outcome {
            AttemptOutcome::Timeout => CallFailure::Timeout,
            AttemptOutcome::Limit => CallFailure::Limit,
            AttemptOutcome::Invalid => CallFailure::Invalid,
            _ => CallFailure::Error,
        }
    }
}

/// Result of one provider call.
pub type CallResult = Result<CallOk, CallFailure>;

/// Executor-agnostic future returned by `ChainProvider::call`, in the style of `toolaah_clock::Sleep`.
pub type CallFuture = Pin<Box<dyn Future<Output = CallResult> + Send + 'static>>;

/// One provider the chain can run. The provider stops its work by `deadline`;
/// the chain also drops the future once the deadline passes.
pub trait ChainProvider: Send + Sync {
    /// Cloud or local.
    fn kind(&self) -> ProviderKind;
    /// Starts one attempt for `req` that must finish by `deadline`.
    fn call(&self, req: &ExtractRequest, deadline: Mono) -> CallFuture;
}

/// A job's prompt for one request: system text, filled user text and output schema.
#[derive(Clone, Debug, PartialEq)]
pub struct Filled {
    /// `system.txt`.
    pub system: String,
    /// `user.tmpl` with `{ctx}` and `{input}` filled.
    pub user: String,
    /// Schema name sent to the provider: the request's `job`.
    pub schema_name: String,
    /// `schema.json`.
    pub schema: Value,
}

/// Fills the prompt for a request (M30 "prompt fill + schema load (in adapter)").
pub trait PromptSource: Send + Sync {
    /// The filled prompt, or `None` when the job or version is unknown or a
    /// file is missing or bad.
    fn fill(&self, req: &ExtractRequest) -> Option<Filled>;
}

/// Prompts read from `<root>/<job dir>/<prompt_ver>/{system.txt,user.tmpl,schema.json}`.
#[derive(Clone, Debug)]
pub struct FilePrompts {
    root: PathBuf,
}

impl FilePrompts {
    /// Prompts under `root` (the repo's `prompts/`).
    pub fn new(root: impl Into<PathBuf>) -> FilePrompts {
        FilePrompts { root: root.into() }
    }
}

impl PromptSource for FilePrompts {
    fn fill(&self, req: &ExtractRequest) -> Option<Filled> {
        let dir = match req.job.as_str() {
            "wa_intent" => "job_a",
            "doc_extract" => "job_b",
            "allot_extract" => "job_c",
            _ => return None,
        };
        // A version is one plain path segment, so it never leaves the job directory.
        let ver = req.prompt_ver.as_str();
        let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
        if ver.is_empty() || !ver.bytes().all(plain) {
            return None;
        }
        let base = self.root.join(dir).join(ver);
        let system = std::fs::read_to_string(base.join("system.txt")).ok()?;
        let template = std::fs::read_to_string(base.join("user.tmpl")).ok()?;
        let schema = std::fs::read_to_string(base.join("schema.json")).ok()?;
        let schema: Value = serde_json::from_str(&schema).ok()?;
        let user = fill_user(&template, &fill_value(&req.ctx)?, &fill_value(&req.input)?);
        if user.matches("<input>").count() != 1 || user.matches("</input>").count() != 1 {
            return None;
        }
        Some(Filled {
            system,
            user,
            schema_name: req.job.clone(),
            schema,
        })
    }
}

/// A JSON object as compact JSON with every `<` and `>` escaped
/// (prompts/job_c/README.md "Fill rule").
fn fill_value(text: &str) -> Option<String> {
    let object = serde_json::from_str::<Map<String, Value>>(text).ok()?;
    let compact = serde_json::to_string(&object).ok()?;
    Some(compact.replace('<', "\\u003c").replace('>', "\\u003e"))
}

/// Replaces `{ctx}` and `{input}` in one left-to-right pass; inserted text is never rescanned.
fn fill_user(template: &str, ctx: &str, input: &str) -> String {
    let mut out = String::with_capacity(template.len() + ctx.len() + input.len());
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if let Some(r) = tail.strip_prefix("{ctx}") {
            out.push_str(ctx);
            rest = r;
        } else if let Some(r) = tail.strip_prefix("{input}") {
            out.push_str(input);
            rest = r;
        } else {
            out.push('{');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

/// A checked step and the provider it runs on.
type Resolved<'a> = (&'a ChainStep, &'a Arc<dyn ChainProvider>);

/// How a step that got a permit ended.
enum Held {
    /// The provider finished, or the deadline passed first.
    Done(CallResult),
    /// A higher `attempt_id` arrived for the claim; the provider was dropped.
    Superseded,
}

/// The M29 chain runner: providers by name on an injected clock, with one
/// shared set of permit pools and the attempt fence.
pub struct ChainAdapter {
    clock: Arc<dyn Clock>,
    providers: HashMap<String, Arc<dyn ChainProvider>>,
    permits: Permits,
    test_role: bool,
}

impl ChainAdapter {
    /// Builds a chain runner over `providers`, keyed by `chain[].provider`.
    pub fn new(
        clock: Arc<dyn Clock>,
        providers: HashMap<String, Arc<dyn ChainProvider>>,
    ) -> ChainAdapter {
        let permits = Permits::new(Arc::clone(&clock));
        ChainAdapter {
            clock,
            providers,
            permits,
            test_role: false,
        }
    }

    /// Allows `mock` chain entries when `is_test_role` (03-hld-test §3).
    pub fn with_test_role(mut self, is_test_role: bool) -> ChainAdapter {
        self.test_role = is_test_role;
        self
    }

    /// Checks the chain and resolves each step's provider; calls none of them.
    fn resolve<'a>(&'a self, chain: &'a [ChainStep]) -> Result<Vec<Resolved<'a>>, Error> {
        if chain.is_empty() || chain.len() > MAX_STEPS {
            return Err(invalid("chain must have 1 to 4 steps"));
        }
        let names = chain.iter().map(|step| step.provider.as_str());
        mock::check_chain_role(names, self.test_role).map_err(|e| invalid(e.to_string()))?;
        let mut steps = Vec::with_capacity(chain.len());
        let mut seen_local = false;
        for step in chain {
            if step.provider.is_empty() {
                return Err(invalid("chain[].provider must not be empty"));
            }
            if step.cap_ms == Some(0) {
                return Err(invalid("chain[].cap_ms must be at least 1 or null"));
            }
            let Some(provider) = self.providers.get(&step.provider) else {
                return Err(invalid(format!("unknown provider {:?}", step.provider)));
            };
            match provider.kind() {
                ProviderKind::Cloud if seen_local => {
                    return Err(invalid("a local step must come after every cloud step"));
                }
                ProviderKind::Local if seen_local => {
                    return Err(invalid("chain may have at most one local step"));
                }
                ProviderKind::Local => seen_local = true,
                ProviderKind::Cloud => {}
            }
            steps.push((step, provider));
        }
        Ok(steps)
    }

    async fn run(&self, req: ExtractRequest) -> Result<ExtractResponse, Error> {
        let start = self.clock.monotonic();
        let steps = self.resolve(&req.chain)?;
        let mut window_end: Option<Mono> = None;
        let mut attempts = Vec::with_capacity(steps.len());
        let mut queue = Duration::ZERO;
        for (step, provider) in steps {
            let now = self.clock.monotonic();
            let budget = match provider.kind() {
                ProviderKind::Cloud => {
                    let end =
                        *window_end.get_or_insert_with(|| after(now, millis(req.cloud_window_ms)));
                    let left = end.as_duration().saturating_sub(now.as_duration());
                    if left < MIN_CLOUD_LEFT {
                        None
                    } else {
                        Some(step.cap_ms.map_or(left, |cap| millis(cap).min(left)))
                    }
                }
                ProviderKind::Local => Some(millis(req.local_deadline_ms)).filter(|d| !d.is_zero()),
            };
            let Some(budget) = budget else {
                attempts.push(ExtractAttempt::new(
                    step.provider.clone(),
                    AttemptOutcome::Skipped,
                    0,
                ));
                continue;
            };
            let deadline = after(now, budget);
            let class = match provider.kind() {
                ProviderKind::Cloud => PermitClass::Cloud,
                ProviderKind::Local => PermitClass::Local,
            };
            let grant = self
                .permits
                .acquire(class, &req.claim_key, req.attempt_id, budget)
                .await;
            let grant = match grant {
                Ok(grant) => grant,
                Err(refusal) => {
                    queue = queue.saturating_add(refusal.queue());
                    let ms = elapsed_ms(now, self.clock.monotonic());
                    attempts.push(ExtractAttempt::new(
                        step.provider.clone(),
                        refusal.outcome(),
                        ms,
                    ));
                    if refusal.outcome() == AttemptOutcome::Fenced {
                        return Ok(self.exhausted(start, queue, attempts));
                    }
                    continue;
                }
            };
            queue = queue.saturating_add(grant.queue());
            let call = provider.call(&req, deadline);
            let sleep = self.clock.sleep_until(deadline);
            let held = tokio::select! {
                biased;
                () = grant.superseded() => Held::Superseded,
                r = call => Held::Done(r),
                () = sleep => Held::Done(Err(CallFailure::Timeout)),
            };
            drop(grant);
            let ms = elapsed_ms(now, self.clock.monotonic());
            let result = match held {
                Held::Done(result) => result,
                Held::Superseded => {
                    attempts.push(ExtractAttempt::new(
                        step.provider.clone(),
                        AttemptOutcome::Fenced,
                        ms,
                    ));
                    return Ok(self.exhausted(start, queue, attempts));
                }
            };
            match result {
                Ok(ok) => {
                    attempts.push(ExtractAttempt::new(
                        step.provider.clone(),
                        AttemptOutcome::Ok,
                        ms,
                    ));
                    let latency = elapsed_ms(start, self.clock.monotonic());
                    let mut resp =
                        ExtractResponse::new(ExtractStatus::Ok, latency, duration_ms(queue));
                    resp.json = Some(ok.json);
                    resp.provider = Some(step.provider.clone());
                    resp.model = Some(ok.model);
                    resp.attempts = attempts;
                    return Ok(resp);
                }
                Err(failure) => {
                    attempts.push(ExtractAttempt::new(
                        step.provider.clone(),
                        failure.outcome(),
                        ms,
                    ));
                }
            }
        }
        Ok(self.exhausted(start, queue, attempts))
    }

    /// The `exhausted` response for a chain that started at `start`.
    fn exhausted(
        &self,
        start: Mono,
        queue: Duration,
        attempts: Vec<ExtractAttempt>,
    ) -> ExtractResponse {
        let latency = elapsed_ms(start, self.clock.monotonic());
        let mut resp = ExtractResponse::new(ExtractStatus::Exhausted, latency, duration_ms(queue));
        resp.attempts = attempts;
        resp
    }
}

impl AiAdapter for ChainAdapter {
    // `async_trait` is only a dev-dependency, so this is its expansion written out.
    fn extract<'life0, 'async_trait>(
        &'life0 self,
        req: ExtractRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ExtractResponse, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.run(req))
    }
}

fn invalid(detail: impl Into<std::borrow::Cow<'static, str>>) -> Error {
    Error::new(ErrorCode::Validation, detail)
}

fn millis(ms: u32) -> Duration {
    Duration::from_millis(u64::from(ms))
}

/// `now + d`, saturating at the largest reading.
fn after(now: Mono, d: Duration) -> Mono {
    now.checked_add(d)
        .unwrap_or(Mono::from_duration(Duration::MAX))
}

/// Milliseconds from `from` to `to`, saturating into `u32`.
fn elapsed_ms(from: Mono, to: Mono) -> u32 {
    duration_ms(to.as_duration().saturating_sub(from.as_duration()))
}

/// `d` in whole milliseconds, saturating into `u32`.
fn duration_ms(d: Duration) -> u32 {
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
}
