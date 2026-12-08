//! Test doubles for the edge tests: a fake `Clock`, gated `Read`/`Settings` wrappers over the
//! `mockall` mocks, and helpers that drive the router in process with `oneshot`.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use serde_json::Value;
use tokio::sync::Semaphore;
use toolaah_api::edge::{AppState, SourceAuth, with_source_auth};
use toolaah_api::router::router;
use toolaah_ports::{
    Clock, Db, Error, IstDate, MockRead, MockSettings, Mono, Page, PageReq, Read, Setting,
    Settings, UtcTime, WriteCtx,
};
use toolaah_types::Version;

/// Test clock moved only by `advance`. `toolaah-clock` is not a dependency of `toolaah-api`, so
/// this mirrors its `FakeClock` behind the `Clock` port the crate does see.
#[derive(Clone, Default)]
pub struct FakeClock {
    state: Arc<Mutex<FakeState>>,
}

#[derive(Default)]
struct FakeState {
    mono: Duration,
    sleepers: Vec<(Duration, Waker)>,
}

impl FakeClock {
    fn lock(&self) -> MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Moves monotonic time forward and wakes every sleeper that is now due.
    pub fn advance(&self, d: Duration) {
        let due: Vec<Waker> = {
            let mut s = self.lock();
            s.mono += d;
            let mono = s.mono;
            let (due, pending) = std::mem::take(&mut s.sleepers)
                .into_iter()
                .partition(|(at, _)| *at <= mono);
            s.sleepers = pending;
            due.into_iter().map(|(_, w)| w).collect()
        };
        for w in due {
            w.wake();
        }
    }
}

impl Clock for FakeClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(0)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(self.lock().mono)
    }

    fn sleep_until(&self, deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(FakeSleep {
            clock: self.clone(),
            deadline: deadline.as_duration(),
        })
    }
}

struct FakeSleep {
    clock: FakeClock,
    deadline: Duration,
}

impl Future for FakeSleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut s = self.clock.lock();
        if s.mono >= self.deadline {
            return Poll::Ready(());
        }
        s.sleepers.push((self.deadline, cx.waker().clone()));
        Poll::Pending
    }
}

/// A gate: calls count themselves in `entered`, then wait for a permit that `open` hands out.
#[derive(Clone)]
pub struct Gate {
    pub entered: Arc<AtomicUsize>,
    permits: Arc<Semaphore>,
}

impl Gate {
    pub fn closed() -> Gate {
        Gate {
            entered: Arc::new(AtomicUsize::new(0)),
            permits: Arc::new(Semaphore::new(0)),
        }
    }

    async fn pass(&self) {
        self.entered.fetch_add(1, Ordering::SeqCst);
        let permit = self.permits.acquire().await.expect("gate semaphore open");
        permit.forget();
    }

    pub fn open(&self, n: usize) {
        self.permits.add_permits(n);
    }

    /// Yields to the runtime until `n` calls wait at the gate. No real sleep.
    pub async fn wait_entered(&self, n: usize) {
        while self.entered.load(Ordering::SeqCst) < n {
            tokio::task::yield_now().await;
        }
    }
}

/// `Read` whose calls wait at a gate, then answer from the inner `MockRead`.
pub struct GatedRead {
    pub gate: Gate,
    pub inner: MockRead,
}

#[async_trait]
impl Read for GatedRead {
    async fn dashboard(&self, page: PageReq) -> Result<Page, Error> {
        self.gate.pass().await;
        self.inner.dashboard(page).await
    }
    async fn status(&self, page: PageReq) -> Result<Page, Error> {
        self.gate.pass().await;
        self.inner.status(page).await
    }
    async fn pending(&self, page: PageReq) -> Result<Page, Error> {
        self.gate.pass().await;
        self.inner.pending(page).await
    }
    async fn events(
        &self,
        object_type: Option<String>,
        object_id: Option<i64>,
        page: PageReq,
    ) -> Result<Page, Error> {
        self.gate.pass().await;
        self.inner.events(object_type, object_id, page).await
    }
}

/// `Settings` whose `set` waits at a gate, then answers from the inner `MockSettings`.
pub struct GatedSettings {
    pub gate: Gate,
    pub inner: MockSettings,
}

#[async_trait]
impl Settings for GatedSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        self.inner.get(key)
    }
    async fn set(
        &self,
        ctx: &WriteCtx,
        key: &str,
        expected: Version,
        value: String,
    ) -> Result<Setting, Error> {
        self.gate.pass().await;
        self.inner.set(ctx, key, expected, value).await
    }
}

/// The bridge bearer the injected `SourceAuth` accepts (CR-093).
pub const BRIDGE_BEARER: &str = "Bearer bridge-secret";

/// Accepts only the token in [`BRIDGE_BEARER`].
struct Bridge;

impl SourceAuth for Bridge {
    fn verify(&self, token: &str) -> bool {
        token == "bridge-secret"
    }
}

/// The router over the given ports and a fresh fake clock, with the test `SourceAuth` injected.
pub fn app(
    read: impl Read + 'static,
    settings: impl Settings + 'static,
    db: impl Db + 'static,
) -> (Router, FakeClock) {
    let clock = FakeClock::default();
    let state = AppState::new(
        Arc::new(read),
        Arc::new(settings),
        Arc::new(db),
        Arc::new(clock.clone()),
    );
    (with_source_auth(router(state), Arc::new(Bridge)), clock)
}

/// A page with these items and cursor.
pub fn page(items: &[&str], next_cursor: Option<&str>) -> Page {
    let mut p = Page::default();
    p.items = items.iter().map(|s| s.to_string()).collect();
    p.next_cursor = next_cursor.map(str::to_string);
    p
}

pub fn get(uri: &str) -> Request<Body> {
    Request::get(uri).body(Body::empty()).expect("request")
}

/// A PATCH with all the write headers set; tests drop or change them with `patch_with`.
pub fn patch(uri: &str, body: &str) -> Request<Body> {
    patch_with(
        uri,
        &[
            ("if-match", "3"),
            ("idempotency-key", "k-1"),
            ("x-source", "ui"),
        ],
        body,
    )
}

pub fn patch_with(uri: &str, headers: &[(&str, &str)], body: &str) -> Request<Body> {
    let mut b = Request::patch(uri).header("content-type", "application/json");
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    b.body(Body::from(body.to_string())).expect("request")
}

/// Sends one request in process and returns status, headers and the JSON body (`Null` when empty).
pub async fn send(app: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, Value) {
    let res = tower::ServiceExt::oneshot(app.clone(), req)
        .await
        .expect("infallible");
    split(res).await
}

pub async fn split(res: axum::response::Response) -> (StatusCode, HeaderMap, Value) {
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = to_bytes(res.into_body(), usize::MAX).await.expect("body");
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("JSON body")
    };
    (status, headers, body)
}

/// Asserts a problem+json response with this status and code.
pub fn assert_problem(
    status: StatusCode,
    headers: &HeaderMap,
    body: &Value,
    want: u16,
    code: &str,
) {
    assert_eq!(status.as_u16(), want, "status for {code}: {body}");
    assert_eq!(
        headers.get("content-type").and_then(|v| v.to_str().ok()),
        Some("application/problem+json"),
        "content-type for {code}"
    );
    assert_eq!(body["type"], format!("urn:toolaah:err:{code}"));
    assert_eq!(body["code"], code);
    assert_eq!(body["status"], want);
    assert!(body["code_num"].is_u64(), "code_num for {code}");
    assert!(body["trace_id"].is_string(), "trace_id for {code}");
    assert!(body["title"].is_string(), "title for {code}");
    assert!(body["fields"].is_array(), "fields for {code}");
}
