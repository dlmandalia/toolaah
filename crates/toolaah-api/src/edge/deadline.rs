//! Route-class deadline on the `Clock` port: GET 3 s, writes (UI save) 1.5 s; on expiry the handler
//! future is dropped and the answer is 504 `DEADLINE` (04-lld/00-contracts-api.md §1).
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

/// Hard deadline for reads (04-lld/00-contracts-api.md §1).
pub const READ_DEADLINE: Duration = Duration::from_millis(3000);

/// Hard deadline for a UI save (04-lld/00-contracts-api.md §1).
pub const SAVE_DEADLINE: Duration = Duration::from_millis(1500);

/// The deadline class of a request: GET/HEAD read, any other method a save.
fn class(method: &Method) -> Duration {
    if method == Method::GET || method == Method::HEAD {
        READ_DEADLINE
    } else {
        SAVE_DEADLINE
    }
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
        let now = self.clock.monotonic();
        let at = now
            .checked_add(class(req.method()))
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
