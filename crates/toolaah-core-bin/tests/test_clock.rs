//! CR-120 (D-603): `POST /v1/test/clock` (03-hld-test §4, ADR-019; paths/test.yaml). A default
//! build has no route (404). With the cargo feature `test-clock`, an app from
//! `app::start_test_clock` with `site = "test"` moves the same `FakeClock` the app reads
//! (`AppState.clock`); a bad body is 400 and leaves it unchanged; any other site is 404.

mod common;

use std::net::SocketAddr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const PATH: &str = "/v1/test/clock";

/// One HTTP/1.1 POST of a JSON `body` over a fresh connection; the status and the body.
async fn post(addr: SocketAddr, path: &str, body: &str) -> (u16, String) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: test\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let status = text.split(' ').nth(1).map_or(0, |c| c.parse().unwrap_or(0));
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
    (status, body)
}

#[cfg(not(feature = "test-clock"))]
#[tokio::test]
async fn default_build_has_no_test_clock_route() {
    use common::{FakeConnector, FakeMon, clock, spawn_app, startup};

    let app = spawn_app(startup(
        clock(),
        FakeConnector::ok(FakeMon::healthy()),
        |_, _| {},
    ))
    .await;
    let (status, _) = post(app.addr, PATH, r#"{"set":"2027-03-01T00:00:00Z"}"#).await;
    assert_eq!(status, 404);
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

#[cfg(feature = "test-clock")]
mod feature {
    use serde_json::Value;
    use tokio::task::JoinHandle;
    use toolaah_clock::{Clock, FakeClock, UtcTime};
    use toolaah_core_bin::app;
    use toolaah_core_bin::state::AppState;

    use super::common::{FakeConnector, FakeMon, clock, startup};
    use super::{PATH, post};

    /// 2027-03-01T00:00:00Z in microseconds since the Unix epoch.
    const MAR_1: i64 = 1_803_859_200_000_000;

    struct Served {
        addr: std::net::SocketAddr,
        state: AppState,
        fake: FakeClock,
        done: JoinHandle<u8>,
    }

    impl Served {
        async fn stop(self) {
            self.state.trigger_shutdown();
            assert_eq!(self.done.await.unwrap(), 0);
        }
    }

    /// An app from `start_test_clock` for `site`, on a `FakeClock` shared with the route.
    async fn serve(site: &str) -> Served {
        let c = clock();
        let st = startup(c.clone(), FakeConnector::ok(FakeMon::healthy()), |_, _| {});
        let started = match app::start_test_clock(st, site, (*c).clone()).await {
            Ok(a) => a,
            Err(e) => panic!("start failed: exit {}: {e}", e.exit_code()),
        };
        let addr = started.addr();
        let state = started.state().clone();
        let done = tokio::spawn(started.run());
        Served {
            addr,
            state,
            fake: (*c).clone(),
            done,
        }
    }

    fn json(body: &str) -> Value {
        serde_json::from_str(body).unwrap_or_else(|e| panic!("not JSON ({e}): {body}"))
    }

    fn mono_ms(c: &dyn Clock) -> u64 {
        u64::try_from(c.monotonic().as_duration().as_millis()).unwrap()
    }

    #[tokio::test]
    async fn test_site_sets_and_advances_the_app_clock() {
        let app = serve("test").await;

        let (status, body) = post(app.addr, PATH, r#"{"set":"2027-03-01T00:00:00Z"}"#).await;
        assert_eq!(status, 200, "{body}");
        let reply = json(&body);
        assert_eq!(reply["now_utc_micros"], MAR_1);
        assert_eq!(app.state.clock.now_utc(), UtcTime::from_unix_micros(MAR_1));
        let mono0 = mono_ms(&*app.state.clock);
        assert_eq!(reply["monotonic_ms"], mono0);

        let (status, body) = post(app.addr, PATH, r#"{"advance_ms":1500}"#).await;
        assert_eq!(status, 200, "{body}");
        let reply = json(&body);
        assert_eq!(reply["now_utc_micros"], MAR_1 + 1_500_000);
        assert_eq!(reply["monotonic_ms"], mono0 + 1500);
        assert_eq!(
            app.state.clock.now_utc(),
            UtcTime::from_unix_micros(MAR_1 + 1_500_000)
        );
        assert_eq!(mono_ms(&*app.state.clock), mono0 + 1500);
        assert_eq!(app.fake.now_utc(), app.state.clock.now_utc());

        let (status, body) = post(app.addr, PATH, r#"{"set":"2027-03-01T00:00:00+00:00"}"#).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(json(&body)["now_utc_micros"], MAR_1);

        let (status, body) = post(app.addr, PATH, r#"{"set":"2027-03-01T00:00:02.250000Z"}"#).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(json(&body)["now_utc_micros"], MAR_1 + 2_250_000);
        assert_eq!(
            app.state.clock.now_utc(),
            UtcTime::from_unix_micros(MAR_1 + 2_250_000)
        );
        assert_eq!(
            mono_ms(&*app.state.clock),
            mono0 + 1500,
            "set moves wall time only"
        );

        app.stop().await;
    }

    #[tokio::test]
    async fn test_site_bad_bodies_are_400_and_leave_the_clock() {
        let app = serve("test").await;
        let (status, _) = post(app.addr, PATH, r#"{"set":"2027-03-01T00:00:00Z"}"#).await;
        assert_eq!(status, 200);
        let before = (app.state.clock.now_utc(), app.state.clock.monotonic());

        for body in [
            "not json",
            "",
            "[]",
            "{}",
            r#"{"set":"2027-03-01T00:00:00Z","advance_ms":1}"#,
            r#"{"reset":true}"#,
            r#"{"set":null}"#,
            r#"{"advance_ms":null}"#,
            r#"{"set":1}"#,
            r#"{"set":"2027-03-01T05:30:00+05:30"}"#,
            r#"{"set":"2027-03-01T00:00:00-00:00"}"#,
            r#"{"set":"2027-02-30T00:00:00Z"}"#,
            r#"{"advance_ms":-1}"#,
            r#"{"advance_ms":1.5}"#,
            r#"{"advance_ms":"10"}"#,
            r#"{"advance_ms":18446744073709551616}"#,
        ] {
            let (status, reply) = post(app.addr, PATH, body).await;
            assert_eq!(status, 400, "{body:?}: {reply}");
            let problem = json(&reply);
            assert_eq!(problem["code"], "VALIDATION", "{body:?}");
            assert_eq!(problem["code_num"], 1001, "{body:?}");
            assert_eq!(problem["status"], 400, "{body:?}");
            assert!(problem["trace_id"].is_string(), "{body:?}");
            assert_eq!(
                (app.state.clock.now_utc(), app.state.clock.monotonic()),
                before,
                "{body:?} moved the clock"
            );
        }

        app.stop().await;
    }

    #[tokio::test]
    async fn other_site_has_no_test_clock_route() {
        let app = serve("prod").await;
        let before = app.state.clock.now_utc();
        let (status, _) = post(app.addr, PATH, r#"{"set":"2027-03-01T00:00:00Z"}"#).await;
        assert_eq!(status, 404);
        assert_eq!(app.state.clock.now_utc(), before);
        app.stop().await;
    }
}
