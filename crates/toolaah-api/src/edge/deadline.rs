//! Route-class deadline on the `Clock` port (04-lld/02-w2-wiring.md §1), by method and full path:
//!
//! - `sse`: `GET /v1/trades/{id}/events`, no deadline; the stream is never raced.
//! - `wa_in`: `POST /v1/wa/inbound`, 1 s.
//! - `poll`: `GET /v1/wa/outbox` (long-poll `wait_ms`), 30 s.
//! - `read`: any other `GET`/`HEAD`, 5 s.
//! - `save`: any other method, 1.5 s.
//!
//! The query string does not change the class. On expiry the handler future is dropped and the
//! answer is 504 `DEADLINE` (04-lld/00-contracts-api.md §1).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::extract::Request;
use axum::http::Method;
use axum::response::{IntoResponse, Response};
use toolaah_ports::{Clock, Error, ErrorCode, Mono};
use tower::{Layer, Service};

use super::Problem;

/// Hard deadline for reads, class `read` (04-lld/02-w2-wiring.md §1).
pub const READ_DEADLINE: Duration = Duration::from_millis(5000);

/// Hard deadline for a UI save, class `save` (04-lld/02-w2-wiring.md §1).
pub const SAVE_DEADLINE: Duration = Duration::from_millis(1500);

/// Hard deadline for `POST /v1/wa/inbound`, class `wa_in` (04-lld/02-w2-wiring.md §1).
pub const WA_IN_DEADLINE: Duration = Duration::from_millis(1000);

/// Hard deadline for `GET /v1/wa/outbox`, class `poll` (04-lld/02-w2-wiring.md §1).
pub const POLL_DEADLINE: Duration = Duration::from_millis(30000);

/// The deadline of a request by method and path; `None` for the `sse` class.
fn class(method: &Method, path: &str) -> Option<Duration> {
    let get = method == Method::GET;
    if get && is_trade_events(path) {
        None
    } else if method == Method::POST && path == "/v1/wa/inbound" {
        Some(WA_IN_DEADLINE)
    } else if get && path == "/v1/wa/outbox" {
        Some(POLL_DEADLINE)
    } else if get || method == Method::HEAD {
        Some(READ_DEADLINE)
    } else {
        Some(SAVE_DEADLINE)
    }
}

/// `/v1/trades/{id}/events` with one non-empty `{id}` segment.
fn is_trade_events(path: &str) -> bool {
    path.strip_prefix("/v1/trades/")
        .and_then(|rest| rest.strip_suffix("/events"))
        .is_some_and(|id| !id.is_empty() && !id.contains('/'))
}

/// Layer that races each request against `Clock::sleep_until`.
#[derive(Clone)]
pub struct DeadlineLayer {
    clock: Arc<dyn Clock>,
}

impl DeadlineLayer {
    /// Deadlines measured on `clock`.
    pub fn new(clock: Arc<dyn Clock>) -> DeadlineLayer {
        DeadlineLayer { clock }
    }
}

impl<S> Layer<S> for DeadlineLayer {
    type Service = Deadline<S>;

    fn layer(&self, inner: S) -> Deadline<S> {
        Deadline {
            inner,
            clock: Arc::clone(&self.clock),
        }
    }
}

/// Service built by `DeadlineLayer`.
#[derive(Clone)]
pub struct Deadline<S> {
    inner: S,
    clock: Arc<dyn Clock>,
}

impl<S> Service<Request> for Deadline<S>
where
    S: Service<Request, Response = Response, Error = Infallible> + Send + 'static,
    S::Future: Send + 'static,
{
    type Response = Response;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response, Infallible>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, req: Request) -> Self::Future {
        let Some(limit) = class(req.method(), req.uri().path()) else {
            return Box::pin(self.inner.call(req));
        };
        let now = self.clock.monotonic();
        let at = now
            .checked_add(limit)
            .unwrap_or(Mono::from_duration(Duration::MAX));
        let sleep = self.clock.sleep_until(at);
        let handler = self.inner.call(req);
        Box::pin(async move {
            tokio::select! {
                biased;
                res = handler => res,
                () = sleep => Ok(Problem::from(Error::new(
                    ErrorCode::Deadline,
                    "route deadline passed",
                ))
                .into_response()),
            }
        })
    }
}
