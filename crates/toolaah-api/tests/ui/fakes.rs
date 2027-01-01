//! A synthetic static directory in a fresh temp folder, an `AppState` builder in the router
//! tests' style, and helpers that drive the router in process with `oneshot`.

use std::future::Future;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes, to_bytes};
use axum::http::{HeaderMap, Method, Request, StatusCode};
use toolaah_api::edge::AppState;
use toolaah_api::router::router_with_ui;
use toolaah_ports::{Clock, IstDate, MockDb, MockRead, MockSettings, Mono, UtcTime};

pub const INDEX: &str = "<!doctype html><title>synthetic ui</title><div id=\"root\"></div>";
pub const APP_JS: &str = "console.log(\"synthetic app\");";
pub const APP_CSS: &str = "body { color: green; }";
pub const SECRET: &str = "synthetic-secret-do-not-serve";

/// Clock whose deadlines never fire, so no request is cut short by the edge.
pub struct StillClock;

impl Clock for StillClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(0)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::pending())
    }
}

/// `AppState::new` over `read`; settings and db mocks fail on any call.
pub fn state_with(read: MockRead) -> AppState {
    AppState::new(
        Arc::new(read),
        Arc::new(MockSettings::new()),
        Arc::new(MockDb::new()),
        Arc::new(StillClock),
    )
}

/// `AppState` with a read mock that fails on any call.
pub fn bare() -> AppState {
    state_with(MockRead::new())
}

/// A unique folder under the temp dir: `static/` holds the UI files, `secret.txt` sits beside it.
/// Removed on drop.
pub struct TempUi {
    base: PathBuf,
}

impl TempUi {
    pub fn new() -> TempUi {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let base = std::env::temp_dir().join(format!("toolaah-api-ui-{}-{n}", std::process::id()));
        // A folder left by an earlier run with the same pid is cleared first.
        let _ = std::fs::remove_dir_all(&base);
        let assets = base.join("static").join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(base.join("static").join("index.html"), INDEX).unwrap();
        std::fs::write(assets.join("app.js"), APP_JS).unwrap();
        std::fs::write(assets.join("app.css"), APP_CSS).unwrap();
        std::fs::write(base.join("secret.txt"), SECRET).unwrap();
        TempUi { base }
    }

    /// The static root.
    pub fn root(&self) -> PathBuf {
        self.base.join("static")
    }

    /// The folder above the root, which holds `secret.txt`.
    #[cfg(unix)]
    pub fn base(&self) -> &Path {
        &self.base
    }

    pub fn app(&self, state: AppState) -> Router {
        router_with_ui(state, &self.root())
    }
}

impl Drop for TempUi {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// Status, headers and body of one in-process request.
pub struct Answer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

pub async fn call(app: &Router, method: Method, uri: &str) -> Answer {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    let res = tower::ServiceExt::oneshot(app.clone(), req)
        .await
        .expect("infallible");
    let status = res.status();
    let headers = res.headers().clone();
    let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    Answer {
        status,
        headers,
        body,
    }
}

pub async fn get(app: &Router, uri: &str) -> Answer {
    call(app, Method::GET, uri).await
}
