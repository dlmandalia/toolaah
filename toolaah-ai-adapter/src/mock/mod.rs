#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! U1.79 (M29): the deterministic `mock` provider step, test role only
//! (03-hld-test §3).
//!
//! In fixture mode (chain name `mock`) a call reads one fixture file,
//! `<fixture root>/<job>/<key>.json`, and returns its outcome. `job` must be
//! one of [`JOBS`]; the file name is the lowercase hex sha256 of
//!
//! ```text
//! job + "\n" + prompt_ver + "\n" + canonical_input
//! ```
//!
//! where `canonical_input` is `input` (a JSON object) written compactly, with
//! no whitespace outside strings and every object's keys sorted by their
//! UTF-8 bytes at every depth. Array order is kept; strings and numbers are
//! written as `serde_json` writes them. A fixture author can reproduce a key
//! with `printf '%s\n%s\n%s' job ver '{...}' | sha256sum`.
//!
//! A fixture is `{"outcome": "ok"|"timeout"|"limit"|"error"|"invalid",
//! "json": {...}?, "delay_ms": <u32>?}`; unknown fields are rejected. A
//! missing or bad fixture, an unknown job or a non-object input gives
//! `invalid` (fail closed). `delay_ms` runs on the injected [`Clock`]; a delay
//! past the step deadline ends as `timeout` at the deadline.
//!
//! A chain name `mock:<outcome>` forces that outcome with no file read and no
//! delay. [`check_chain_role`] refuses any mock entry outside the test role.
//!
//! CR-171: [`MockChainStep`] runs a [`MockProvider`] as a chain step (cloud
//! kind; a failure maps through [`CallFailure::from_outcome`]), and
//! [`chain_steps`] builds the six named steps, `mock` and `mock:ok|timeout|
//! limit|error|invalid`, the only steps the binary registers under
//! `--mock-fixtures <dir>`.

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use toolaah_ports::{AttemptOutcome, Clock, ExtractRequest, Mono};

use crate::chain::{CallFailure, CallFuture, CallOk, ChainProvider, ProviderKind};

/// Chain name of the fixture-lookup provider (03-hld-test §3).
pub const PROVIDER_NAME: &str = "mock";
/// Model reported on every mock reply.
pub const MODEL: &str = "mock";
/// Job names a fixture path may use (`contracts/schemas/`).
pub const JOBS: [&str; 3] = ["wa_intent", "doc_extract", "allot_extract"];

/// A provider's successful step: JSON object text and the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepReply {
    /// The reply, JSON object text.
    pub json: String,
    /// Model that produced it.
    pub model: String,
    /// Monotonic time the step took.
    pub ms: u32,
}

/// A provider's failed step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepFailure {
    /// Why the step failed.
    pub outcome: AttemptOutcome,
    /// Monotonic time the step took.
    pub ms: u32,
}

/// Result of one provider step.
pub type StepResult = Result<StepReply, StepFailure>;

/// The step's future, boxed by hand (`async-trait` is dev-only).
pub type StepFuture = Pin<Box<dyn Future<Output = StepResult> + Send>>;

/// One provider in a chain, called once per step with the step deadline.
pub trait StepProvider: Send + Sync {
    /// The chain name this provider was built from.
    fn name(&self) -> &str;
    /// Runs one step for `req`; it must resolve by `deadline`.
    fn call(&self, req: &ExtractRequest, deadline: Mono) -> StepFuture;
}

/// Why a mock name or chain was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MockError {
    /// `mock:<suffix>` with a suffix that is not an outcome.
    UnknownOutcome(String),
    /// A name that is neither `mock` nor `mock:<outcome>`.
    NotMock(String),
    /// A mock entry in a chain outside the test role.
    MockOutsideTestRole {
        /// The refused chain entry, as given.
        provider: String,
    },
}

impl fmt::Display for MockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MockError::UnknownOutcome(name) => write!(f, "unknown mock outcome in {name:?}"),
            MockError::NotMock(name) => write!(f, "{name:?} is not a mock provider name"),
            MockError::MockOutsideTestRole { provider } => {
                write!(f, "provider {provider:?} is allowed only in the test role")
            }
        }
    }
}

impl std::error::Error for MockError {}

/// The outcomes a fixture or a forced name can give.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Outcome {
    Ok,
    Timeout,
    Limit,
    Error,
    Invalid,
}

impl Outcome {
    fn parse(s: &str) -> Option<Outcome> {
        match s {
            "ok" => Some(Outcome::Ok),
            "timeout" => Some(Outcome::Timeout),
            "limit" => Some(Outcome::Limit),
            "error" => Some(Outcome::Error),
            "invalid" => Some(Outcome::Invalid),
            _ => None,
        }
    }

    fn failure(self) -> AttemptOutcome {
        match self {
            Outcome::Ok => AttemptOutcome::Ok,
            Outcome::Timeout => AttemptOutcome::Timeout,
            Outcome::Limit => AttemptOutcome::Limit,
            Outcome::Error => AttemptOutcome::Error,
            Outcome::Invalid => AttemptOutcome::Invalid,
        }
    }
}

/// A fixture file (03-hld-test §3).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    outcome: Outcome,
    #[serde(default)]
    json: Option<Map<String, Value>>,
    #[serde(default)]
    delay_ms: u32,
}

/// What a call answers once its delay is over.
enum Planned {
    Reply(String),
    Fail(AttemptOutcome),
}

#[derive(Clone, Copy, Debug)]
enum Mode {
    Fixtures,
    Forced(Outcome),
}

/// The `mock` provider. Stateless: every call reads its fixture afresh.
pub struct MockProvider {
    name: String,
    clock: Arc<dyn Clock>,
    fixture_root: PathBuf,
    mode: Mode,
}

impl MockProvider {
    /// Builds the provider for chain name `name`: `mock` looks fixtures up
    /// under `fixture_root`, `mock:<outcome>` forces that outcome.
    pub fn new(
        name: &str,
        clock: Arc<dyn Clock>,
        fixture_root: PathBuf,
    ) -> Result<MockProvider, MockError> {
        let mode = if name == PROVIDER_NAME {
            Mode::Fixtures
        } else if let Some(suffix) = name.strip_prefix("mock:") {
            match Outcome::parse(suffix) {
                Some(o) => Mode::Forced(o),
                None => return Err(MockError::UnknownOutcome(name.to_owned())),
            }
        } else {
            return Err(MockError::NotMock(name.to_owned()));
        };
        Ok(MockProvider {
            name: name.to_owned(),
            clock,
            fixture_root,
            mode,
        })
    }

    /// The fixture's answer and delay, or `None` to fail closed.
    fn lookup(&self, req: &ExtractRequest) -> Option<(Planned, u32)> {
        let job = JOBS.iter().find(|j| **j == req.job)?;
        let key = fixture_key(job, &req.prompt_ver, &req.input)?;
        let path = self.fixture_root.join(job).join(format!("{key}.json"));
        let bytes = std::fs::read(path).ok()?;
        let fixture: Fixture = serde_json::from_slice(&bytes).ok()?;
        let planned = match fixture.outcome {
            Outcome::Ok => {
                Planned::Reply(serde_json::to_string(&Value::Object(fixture.json?)).ok()?)
            }
            other => Planned::Fail(other.failure()),
        };
        Some((planned, fixture.delay_ms))
    }
}

impl StepProvider for MockProvider {
    fn name(&self) -> &str {
        &self.name
    }

    fn call(&self, req: &ExtractRequest, deadline: Mono) -> StepFuture {
        let clock = Arc::clone(&self.clock);
        let start = clock.monotonic();
        let plan = match self.mode {
            Mode::Forced(Outcome::Ok) => Some((Planned::Reply("{}".to_owned()), 0)),
            Mode::Forced(o) => Some((Planned::Fail(o.failure()), 0)),
            Mode::Fixtures => self.lookup(req),
        };
        Box::pin(async move {
            let elapsed = |clock: &dyn Clock| {
                let d = clock
                    .monotonic()
                    .as_duration()
                    .saturating_sub(start.as_duration());
                u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
            };
            let Some((planned, delay_ms)) = plan else {
                return Err(StepFailure {
                    outcome: AttemptOutcome::Invalid,
                    ms: elapsed(&*clock),
                });
            };
            match start.checked_add(Duration::from_millis(u64::from(delay_ms))) {
                Some(due) if due <= deadline => {
                    clock.sleep_until(due).await;
                    let ms = elapsed(&*clock);
                    match planned {
                        Planned::Reply(json) => Ok(StepReply {
                            json,
                            model: MODEL.to_owned(),
                            ms,
                        }),
                        Planned::Fail(outcome) => Err(StepFailure { outcome, ms }),
                    }
                }
                _ => {
                    clock.sleep_until(deadline).await;
                    Err(StepFailure {
                        outcome: AttemptOutcome::Timeout,
                        ms: elapsed(&*clock),
                    })
                }
            }
        })
    }
}

/// A [`MockProvider`] as a chain step: cloud kind, a reply is `CallOk`, a
/// failure is [`CallFailure::from_outcome`] of its outcome.
pub struct MockChainStep {
    provider: MockProvider,
}

impl MockChainStep {
    /// Wraps `provider` as a chain step.
    pub fn new(provider: MockProvider) -> MockChainStep {
        MockChainStep { provider }
    }
}

impl ChainProvider for MockChainStep {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Cloud
    }

    fn call(&self, req: &ExtractRequest, deadline: Mono) -> CallFuture {
        let step = self.provider.call(req, deadline);
        Box::pin(async move {
            match step.await {
                Ok(reply) => Ok(CallOk {
                    json: reply.json,
                    model: reply.model,
                }),
                Err(failure) => Err(CallFailure::from_outcome(failure.outcome)),
            }
        })
    }
}

/// The six mock chain names and their modes.
const STEPS: [(&str, Mode); 6] = [
    (PROVIDER_NAME, Mode::Fixtures),
    ("mock:ok", Mode::Forced(Outcome::Ok)),
    ("mock:timeout", Mode::Forced(Outcome::Timeout)),
    ("mock:limit", Mode::Forced(Outcome::Limit)),
    ("mock:error", Mode::Forced(Outcome::Error)),
    ("mock:invalid", Mode::Forced(Outcome::Invalid)),
];

/// The chain steps `mock` (fixtures under `fixture_root`) and
/// `mock:ok|timeout|limit|error|invalid`, keyed by their chain names.
pub fn chain_steps(
    clock: Arc<dyn Clock>,
    fixture_root: PathBuf,
) -> HashMap<String, Arc<dyn ChainProvider>> {
    STEPS
        .into_iter()
        .map(|(name, mode)| {
            let provider = MockProvider {
                name: name.to_owned(),
                clock: Arc::clone(&clock),
                fixture_root: fixture_root.clone(),
                mode,
            };
            let step: Arc<dyn ChainProvider> = Arc::new(MockChainStep::new(provider));
            (name.to_owned(), step)
        })
        .collect()
}

/// The fixture key for a request: lowercase hex sha256 of
/// `job\nprompt_ver\ncanonical_input`, or `None` when `input_json` is not a
/// JSON object.
pub fn fixture_key(job: &str, prompt_ver: &str, input_json: &str) -> Option<String> {
    let input: Value = serde_json::from_str(input_json).ok()?;
    if !input.is_object() {
        return None;
    }
    let mut canonical = String::new();
    write_canonical(&input, &mut canonical)?;
    let mut hasher = Sha256::new();
    hasher.update(job.as_bytes());
    hasher.update(b"\n");
    hasher.update(prompt_ver.as_bytes());
    hasher.update(b"\n");
    hasher.update(canonical.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest.iter() {
        hex.push_str(&format!("{b:02x}"));
    }
    Some(hex)
}

/// Compact JSON with object keys sorted by UTF-8 bytes at every depth.
fn write_canonical(v: &Value, out: &mut String) -> Option<()> {
    match v {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            out.push('{');
            for (i, (k, val)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).ok()?);
                out.push(':');
                write_canonical(val, out)?;
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, val) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(val, out)?;
            }
            out.push(']');
        }
        other => out.push_str(&serde_json::to_string(other).ok()?),
    }
    Some(())
}

/// Refuses a chain with a mock entry unless `is_test_role` (03-hld-test §3).
/// An entry is a mock entry when, trimmed and ASCII-lowercased, it is `mock`
/// or starts with `mock:`.
pub fn check_chain_role<'a>(
    providers: impl IntoIterator<Item = &'a str>,
    is_test_role: bool,
) -> Result<(), MockError> {
    if is_test_role {
        return Ok(());
    }
    for provider in providers {
        let p = provider.trim().to_ascii_lowercase();
        if p == PROVIDER_NAME || p.starts_with("mock:") {
            return Err(MockError::MockOutsideTestRole {
                provider: provider.to_owned(),
            });
        }
    }
    Ok(())
}
