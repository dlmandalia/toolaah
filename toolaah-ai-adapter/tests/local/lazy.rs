//! CR-083 (ADR-025): the lazily addressed `local` step. A chain without
//! `local` never consults the resolver or posts; a chain ending in `local`
//! picks the address once and reuses it. Fake clock, fake transport.

use std::collections::HashMap;
use std::ffi::OsString;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;
use toolaah_ai_adapter::chain::{
    self, CallFailure, CallFuture, ChainAdapter, ChainProvider, Filled, PromptSource,
};
use toolaah_ai_adapter::local::{
    self, COMPOSE_ADDR, HttpReply, LazyLocalStep, NATIVE_ADDR, Transport, TransportFuture,
};
use toolaah_ai_adapter::{claude, codex};
use toolaah_ports::{
    AiAdapter, AttemptOutcome, ChainStep, ExtractRequest, ExtractResponse, ExtractStatus, Mono,
};

use crate::fake_clock::FakeClock;

const MODEL: &str = "qwen-test";

/// Fills every request with the same prompt and schema.
struct StaticPrompts;

impl PromptSource for StaticPrompts {
    fn fill(&self, req: &ExtractRequest) -> Option<Filled> {
        Some(Filled {
            system: "system".to_owned(),
            user: "user".to_owned(),
            schema_name: req.job.clone(),
            schema: json!({"type": "object"}),
        })
    }
}

/// Records each post's address and answers 200 with a JSON object.
#[derive(Default)]
struct FakeTransport {
    seen: Mutex<Vec<String>>,
}

impl FakeTransport {
    fn seen(&self) -> Vec<String> {
        self.seen.lock().expect("seen").clone()
    }
}

impl Transport for FakeTransport {
    fn post(&self, addr: &str, _body: Vec<u8>) -> TransportFuture {
        self.seen.lock().expect("seen").push(addr.to_owned());
        let body = json!({"content": "{\"a\":1}", "stop_type": "eos"})
            .to_string()
            .into_bytes();
        Box::pin(std::future::ready(Ok(HttpReply { status: 200, body })))
    }
}

/// A cloud step that always fails with `error` and counts its calls.
#[derive(Default)]
struct FailingCloud {
    calls: AtomicUsize,
}

impl ChainProvider for FailingCloud {
    fn kind(&self) -> chain::ProviderKind {
        chain::ProviderKind::Cloud
    }

    fn call(&self, _req: &ExtractRequest, _deadline: Mono) -> CallFuture {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(Err(CallFailure::Error)))
    }
}

/// The lazy step, its resolver count and its transport.
struct Rig {
    step: Arc<LazyLocalStep>,
    resolved: Arc<AtomicUsize>,
    transport: Arc<FakeTransport>,
}

fn rig(override_value: Option<&str>, compose: bool, clock: &FakeClock) -> Rig {
    let resolved = Arc::new(AtomicUsize::new(0));
    let transport = Arc::new(FakeTransport::default());
    let count = Arc::clone(&resolved);
    let step = LazyLocalStep::with_transport(
        override_value.map(OsString::from),
        move || {
            count.fetch_add(1, Ordering::SeqCst);
            compose
        },
        MODEL.to_owned(),
        Arc::new(clock.clone()),
        Arc::new(StaticPrompts),
        transport.clone(),
    );
    Rig {
        step: Arc::new(step),
        resolved,
        transport,
    }
}

impl Rig {
    fn resolved(&self) -> usize {
        self.resolved.load(Ordering::SeqCst)
    }
}

/// An adapter over the two failing cloud steps and the lazy `local` step,
/// keyed by their production wire names.
fn adapter(clock: &FakeClock, rig: &Rig) -> (ChainAdapter, Arc<FailingCloud>, Arc<FailingCloud>) {
    let openai = Arc::new(FailingCloud::default());
    let claude = Arc::new(FailingCloud::default());
    let map: HashMap<String, Arc<dyn ChainProvider>> = [
        (
            codex::PROVIDER_NAME,
            openai.clone() as Arc<dyn ChainProvider>,
        ),
        (
            claude::PROVIDER_NAME,
            claude.clone() as Arc<dyn ChainProvider>,
        ),
        (local::PROVIDER, rig.step.clone() as Arc<dyn ChainProvider>),
    ]
    .into_iter()
    .map(|(name, step)| (name.to_owned(), step))
    .collect();
    let adapter = ChainAdapter::new(Arc::new(clock.clone()), map);
    (adapter, openai, claude)
}

fn request(chain: &[(&str, Option<u32>)], attempt_id: i32) -> ExtractRequest {
    let mut req = ExtractRequest::default();
    req.job = "wa_intent".to_owned();
    req.prompt_ver = "v1".to_owned();
    req.schema_ver = "v1".to_owned();
    req.input = r#"{"text":"buy 5"}"#.to_owned();
    req.ctx = "{}".to_owned();
    req.chain = chain
        .iter()
        .map(|(p, cap)| ChainStep::new(*p, *cap))
        .collect();
    req.claim_key = format!("wa:{attempt_id}");
    req.attempt_id = attempt_id;
    req.cloud_window_ms = 5450;
    req.local_deadline_ms = 12_000;
    req
}

/// The go-live default: the two cloud steps, no `local`.
fn cloud_only(attempt_id: i32) -> ExtractRequest {
    request(
        &[
            (codex::PROVIDER_NAME, Some(3000)),
            (claude::PROVIDER_NAME, None),
        ],
        attempt_id,
    )
}

/// The cloud steps, then `local`.
fn with_local(attempt_id: i32) -> ExtractRequest {
    request(
        &[
            (codex::PROVIDER_NAME, Some(3000)),
            (claude::PROVIDER_NAME, None),
            (local::PROVIDER, None),
        ],
        attempt_id,
    )
}

fn outcomes(resp: &ExtractResponse) -> Vec<(String, AttemptOutcome)> {
    resp.attempts
        .iter()
        .map(|a| (a.provider.clone(), a.outcome))
        .collect()
}

#[tokio::test]
async fn chain_without_local_is_exhausted_and_never_resolves() {
    let clock = FakeClock::new();
    let rig = rig(None, true, &clock);
    assert_eq!(rig.step.kind(), chain::ProviderKind::Local);
    let (adapter, openai, claude) = adapter(&clock, &rig);
    assert_eq!(rig.resolved(), 0, "construction consulted the resolver");

    let resp = adapter.extract(cloud_only(1)).await.expect("response");
    assert_eq!(resp.status, ExtractStatus::Exhausted);
    assert_eq!(
        outcomes(&resp),
        [
            (codex::PROVIDER_NAME.to_owned(), AttemptOutcome::Error),
            (claude::PROVIDER_NAME.to_owned(), AttemptOutcome::Error),
        ]
    );
    assert_eq!(resp.json, None);
    assert_eq!(openai.calls.load(Ordering::SeqCst), 1);
    assert_eq!(claude.calls.load(Ordering::SeqCst), 1);
    assert_eq!(rig.resolved(), 0, "resolver consulted without a local step");
    assert!(rig.transport.seen().is_empty(), "local step posted");
}

#[tokio::test]
async fn local_chain_resolves_once_and_reuses_the_address() {
    for (compose, want) in [(false, NATIVE_ADDR), (true, COMPOSE_ADDR)] {
        let clock = FakeClock::new();
        let rig = rig(None, compose, &clock);
        let (adapter, _, _) = adapter(&clock, &rig);
        for attempt_id in [1, 2] {
            let resp = adapter
                .extract(with_local(attempt_id))
                .await
                .expect("response");
            assert_eq!(resp.status, ExtractStatus::Ok, "{resp:?}");
            assert_eq!(resp.provider.as_deref(), Some(local::PROVIDER));
            assert_eq!(resp.model.as_deref(), Some(MODEL));
        }
        assert_eq!(rig.resolved(), 1, "compose={compose}");
        assert_eq!(rig.transport.seen(), [want, want], "compose={compose}");
    }
}

#[tokio::test]
async fn override_is_used_without_the_resolver() {
    let clock = FakeClock::new();
    let rig = rig(Some("127.0.0.1:9000"), true, &clock);
    let (adapter, _, _) = adapter(&clock, &rig);
    for attempt_id in [1, 2] {
        let resp = adapter
            .extract(with_local(attempt_id))
            .await
            .expect("response");
        assert_eq!(resp.status, ExtractStatus::Ok, "{resp:?}");
    }
    assert_eq!(rig.resolved(), 0);
    assert_eq!(rig.transport.seen(), ["127.0.0.1:9000", "127.0.0.1:9000"]);
}
