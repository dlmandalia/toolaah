//! CR-140: the route-class deadlines of 04-lld/02-w2-wiring.md §1 behind `edge::wrap`, each fired
//! only at its boundary on the fake clock: `read` 5 s, `save` 1.5 s, `wa_in` 1 s, `poll` 30 s, and
//! `sse` with no deadline. A fallback handler that never answers stands in for every route, so the
//! class alone decides when the 504 comes.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use tokio::sync::mpsc;
use toolaah_api::edge::{self, POLL_DEADLINE, READ_DEADLINE, SAVE_DEADLINE, WA_IN_DEADLINE};
use toolaah_api::routes::trades::{self, TradeEvent, TradeEvents, TradeReader, TradesState};
use toolaah_ports::{Error, ErrorCode, MockTradeService, ReallotState, Trade};
use toolaah_types::{TradeId, Version};

use crate::fakes::{FakeClock, Gate, assert_problem, send};

/// Lets every ready task run without moving any clock.
async fn settle() {
    for _ in 0..64 {
        tokio::task::yield_now().await;
    }
}

/// Every path behind `edge::wrap` goes to a handler that counts itself at `gate` and never answers.
fn stalled() -> (Router, FakeClock, Gate) {
    let clock = FakeClock::default();
    let gate = Gate::closed();
    let entered = gate.entered.clone();
    let inner = Router::new().fallback(move || {
        entered.fetch_add(1, Ordering::SeqCst);
        std::future::pending::<StatusCode>()
    });
    (edge::wrap(inner, Arc::new(clock.clone())), clock, gate)
}

fn request(method: &str, uri: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .expect("request")
}

/// `method uri` is still open 1 ms before `deadline` and answers 504 `DEADLINE` at it.
async fn fires_at(method: &str, uri: &str, deadline: Duration) {
    let (app, clock, gate) = stalled();
    let req = request(method, uri);
    let call = tokio::spawn(async move { send(&app, req).await });
    gate.wait_entered(1).await;
    clock.advance(deadline - Duration::from_millis(1));
    settle().await;
    assert!(
        !call.is_finished(),
        "{method} {uri}: no 504 before {deadline:?}"
    );
    clock.advance(Duration::from_millis(1));
    settle().await;
    if !call.is_finished() {
        call.abort();
        panic!("{method} {uri}: no 504 at {deadline:?}");
    }
    let (status, headers, body) = call.await.expect("task");
    assert_problem(status, &headers, &body, 504, "DEADLINE");
    assert_eq!(body["code_num"], 3003, "{method} {uri}");
}

#[tokio::test]
async fn edge_read_deadline_class_read_is_5s() {
    assert_eq!(READ_DEADLINE, Duration::from_millis(5000));
    fires_at("GET", "/v1/status", READ_DEADLINE).await;
    fires_at("HEAD", "/v1/status", READ_DEADLINE).await;
    fires_at("GET", "/v1/wa/inbound", READ_DEADLINE).await;
}

#[tokio::test]
async fn edge_read_deadline_class_save_is_1500ms() {
    assert_eq!(SAVE_DEADLINE, Duration::from_millis(1500));
    fires_at("PATCH", "/v1/settings/ui.theme", SAVE_DEADLINE).await;
    // The outbox ack is a save, not a poll.
    fires_at("POST", "/v1/wa/outbox/5/ack", SAVE_DEADLINE).await;
    fires_at("POST", "/v1/trades/7/events", SAVE_DEADLINE).await;
}

#[tokio::test]
async fn edge_read_deadline_class_wa_in_is_1s() {
    assert_eq!(WA_IN_DEADLINE, Duration::from_millis(1000));
    fires_at("POST", "/v1/wa/inbound", WA_IN_DEADLINE).await;
    fires_at("POST", "/v1/wa/inbound?x=1", WA_IN_DEADLINE).await;
}

#[tokio::test]
async fn edge_read_deadline_class_poll_is_30s() {
    assert_eq!(POLL_DEADLINE, Duration::from_millis(30000));
    fires_at("GET", "/v1/wa/outbox", POLL_DEADLINE).await;
    fires_at("GET", "/v1/wa/outbox?cursor=3&wait_ms=25000", POLL_DEADLINE).await;
}

#[tokio::test]
async fn edge_read_deadline_class_sse_has_none() {
    for uri in ["/v1/trades/7/events", "/v1/trades/7/events?x=1"] {
        let (app, clock, gate) = stalled();
        let req = request("GET", uri);
        let call = tokio::spawn(async move { send(&app, req).await });
        gate.wait_entered(1).await;
        clock.advance(Duration::from_secs(3600));
        settle().await;
        assert!(!call.is_finished(), "{uri}: no deadline on the stream");
        call.abort();
    }
    // Only one non-empty `{id}` segment is the SSE route; other shapes are reads.
    for uri in [
        "/v1/trades//events",
        "/v1/trades/7/x/events",
        "/v1/trades/7/events/",
    ] {
        fires_at("GET", uri, READ_DEADLINE).await;
    }
}

/// `TradeEvents` whose subscribe hands out a channel with no events and keeps its sender.
#[derive(Clone, Default)]
struct HeldEvents {
    tx: Arc<Mutex<Option<mpsc::Sender<TradeEvent>>>>,
}

impl TradeEvents for HeldEvents {
    fn subscribe(
        &self,
        _id: TradeId,
        _after_seq: Option<i64>,
    ) -> Result<mpsc::Receiver<TradeEvent>, Error> {
        let (tx, rx) = mpsc::channel(1);
        *self.tx.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
        Ok(rx)
    }
}

/// The SSE route never reads a trade.
struct NoReader;

impl TradeReader for NoReader {
    fn get(&self, _id: TradeId) -> Pin<Box<dyn Future<Output = Result<Trade, Error>> + Send + '_>> {
        Box::pin(async { Err(Error::new(ErrorCode::NotFound, "no trade")) })
    }
}

#[tokio::test]
async fn edge_read_deadline_class_sse_stream_outlives_30s() {
    let events = HeldEvents::default();
    let state = TradesState::new(
        Arc::new(MockTradeService::new()),
        Arc::new(NoReader),
        Arc::new(events.clone()),
    );
    let clock = FakeClock::default();
    let app = edge::wrap(
        Router::new().nest("/v1", trades::router::<TradesState>().with_state(state)),
        Arc::new(clock.clone()),
    );
    let res = tower::ServiceExt::oneshot(app, request("GET", "/v1/trades/7/events"))
        .await
        .expect("infallible");
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()
            .get(header::CONTENT_TYPE)
            .expect("content-type"),
        "text/event-stream"
    );

    clock.advance(POLL_DEADLINE + Duration::from_secs(1));
    settle().await;
    let tx = events
        .tx
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .expect("subscribed");
    tx.send(TradeEvent::new(
        1,
        TradeId::new(7),
        ReallotState::Done,
        Version::new(2),
    ))
    .await
    .expect("stream still open");
    drop(tx);
    let bytes = to_bytes(res.into_body(), usize::MAX).await.expect("body");
    let text = String::from_utf8(bytes.to_vec()).expect("utf-8");
    assert!(text.starts_with("retry: 2000\n\n"), "{text}");
    assert!(
        text.contains("event: reallot\nid: 7:1\n"),
        "an event sent after the advance arrives: {text}"
    );
    assert!(!text.contains("DEADLINE"), "{text}");
}
