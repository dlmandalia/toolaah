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
//! Every deadline is raced on the injected `Clock`; the adapter keeps no
//! state between calls.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use toolaah_ports::{
    AiAdapter, AttemptOutcome, ChainStep, Clock, Error, ErrorCode, ExtractAttempt, ExtractRequest,
    ExtractResponse, ExtractStatus, Mono,
};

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

/// A checked step and the provider it runs on.
type Resolved<'a> = (&'a ChainStep, &'a Arc<dyn ChainProvider>);

/// The M29 chain runner: providers by name on an injected clock.
pub struct ChainAdapter {
    clock: Arc<dyn Clock>,
    providers: HashMap<String, Arc<dyn ChainProvider>>,
}

impl ChainAdapter {
    /// Builds a chain runner over `providers`, keyed by `chain[].provider`.
    pub fn new(
        clock: Arc<dyn Clock>,
        providers: HashMap<String, Arc<dyn ChainProvider>>,
    ) -> ChainAdapter {
        ChainAdapter { clock, providers }
    }

    /// Checks the chain and resolves each step's provider; calls none of them.
    fn resolve<'a>(&'a self, chain: &'a [ChainStep]) -> Result<Vec<Resolved<'a>>, Error> {
        if chain.is_empty() || chain.len() > MAX_STEPS {
            return Err(invalid("chain must have 1 to 4 steps"));
        }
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
            // U1.75: the permit wait goes here, before the call, and counts against `deadline`.
            let call = provider.call(&req, deadline);
            let sleep = self.clock.sleep_until(deadline);
            let result = tokio::select! {
                biased;
                r = call => r,
                () = sleep => Err(CallFailure::Timeout),
            };
            let ms = elapsed_ms(now, self.clock.monotonic());
            match result {
                Ok(ok) => {
                    attempts.push(ExtractAttempt::new(
                        step.provider.clone(),
                        AttemptOutcome::Ok,
                        ms,
                    ));
                    let latency = elapsed_ms(start, self.clock.monotonic());
                    let mut resp = ExtractResponse::new(ExtractStatus::Ok, latency, 0);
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
        let latency = elapsed_ms(start, self.clock.monotonic());
        let mut resp = ExtractResponse::new(ExtractStatus::Exhausted, latency, 0);
        resp.attempts = attempts;
        Ok(resp)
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
    let d = to.as_duration().saturating_sub(from.as_duration());
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
}
