//! CR-183 (D-663): the opt-in real clock of the test stack. With the cargo feature `test-clock`,
//! `app::test_stack_clock` gives `main`'s `SystemClock` when `TOOLAAH_TEST_REAL_CLOCK` is exactly
//! `1` and the route's `FakeClock` for any other value or none. A test-stack boot on the real
//! clock runs on real time and `POST /v1/test/clock` still answers 200 without moving it.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod common;

#[cfg(feature = "test-clock")]
mod feature {
    use std::net::SocketAddr;
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use toolaah_clock::{Clock, FakeClock, SystemClock, UtcTime};
    use toolaah_core_bin::app::{self, Startup};
    use toolaah_ports::MockIdem;

    use super::common::{FakeConnector, FakeMon, START, clock, fill_except, startup};

    const PATH: &str = "/v1/test/clock";
    /// The bound on every wait that must end, so a wait on the wrong clock fails instead of hanging.
    const BOUND: Duration = Duration::from_secs(5);

    /// A real-time sleep on the tokio timer, never on a `Clock` under test.
    async fn real_sleep(d: Duration) {
        tokio::time::sleep_until(tokio::time::Instant::now() + d).await;
    }

    fn mode_on(fake: &FakeClock) -> Arc<dyn Clock> {
        app::test_stack_clock(Some("1"), Arc::new(SystemClock::new()), fake)
    }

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

    fn micros_apart(a: UtcTime, b: UtcTime) -> u64 {
        (a.unix_micros() - b.unix_micros()).unsigned_abs()
    }

    #[test]
    fn env_name_is_toolaah_test_real_clock() {
        assert_eq!(app::REAL_CLOCK_ENV, "TOOLAAH_TEST_REAL_CLOCK");
    }

    #[tokio::test]
    async fn mode_on_runs_on_real_time() {
        let fake = (*clock()).clone();
        let fake_before = (fake.now_utc(), fake.monotonic());
        let c = mode_on(&fake);

        let m0 = c.monotonic();
        real_sleep(Duration::from_millis(100)).await;
        let moved = c.monotonic().as_duration() - m0.as_duration();
        assert!(
            moved >= Duration::from_millis(50),
            "moved {moved:?} in 100 ms"
        );

        let deadline = c
            .monotonic()
            .checked_add(Duration::from_millis(200))
            .unwrap();
        tokio::time::timeout(BOUND, c.sleep_until(deadline))
            .await
            .expect("sleep_until ends on real time within 5 s");
        assert!(c.monotonic() >= deadline);
        assert_eq!(
            (fake.now_utc(), fake.monotonic()),
            fake_before,
            "fake untouched"
        );
    }

    #[tokio::test]
    async fn mode_off_is_the_route_fake_clock() {
        for env in [None, Some(""), Some("0"), Some("true")] {
            let fake = (*clock()).clone();
            let c = app::test_stack_clock(env, Arc::new(SystemClock::new()), &fake);

            let m0 = c.monotonic();
            real_sleep(Duration::from_millis(100)).await;
            assert_eq!(c.monotonic(), m0, "{env:?}: moved on real time");

            let mut sleep = c.sleep_until(m0.checked_add(Duration::from_millis(200)).unwrap());
            assert!(
                tokio::time::timeout(Duration::from_millis(500), &mut sleep)
                    .await
                    .is_err(),
                "{env:?}: sleep_until ended without a fake advance"
            );
            fake.advance(Duration::from_millis(200));
            tokio::time::timeout(BOUND, sleep)
                .await
                .unwrap_or_else(|_| panic!("{env:?}: sleep_until did not end after the advance"));
            assert_eq!(c.monotonic(), fake.monotonic(), "{env:?}: same FakeClock");
            assert_eq!(c.now_utc(), fake.now_utc(), "{env:?}: same FakeClock");
        }
    }

    #[tokio::test]
    async fn test_stack_boot_on_the_real_clock() {
        let route = (*clock()).clone();
        let real = mode_on(&route);
        let wall = SystemClock::new();
        let st = Startup {
            clock: real,
            ..startup(clock(), FakeConnector::ok(FakeMon::healthy()), |b, _| {
                // A mock in every slot; shutdown calls `Idem::release_own`.
                fill_except(b, "Idem");
                let mut idem = MockIdem::new();
                idem.expect_release_own().returning(|_| Ok(()));
                b.set_idem(Arc::new(idem));
            })
        };
        let started = match app::start_test_stack(st, "test", route.clone()).await {
            Ok(a) => a,
            Err(e) => panic!("test stack start failed: exit {}: {e}", e.exit_code()),
        };
        let addr = started.addr();
        let state = started.state().clone();
        let done = tokio::spawn(started.run());

        let m0 = state.clock.monotonic();
        real_sleep(Duration::from_millis(100)).await;
        let moved = state.clock.monotonic().as_duration() - m0.as_duration();
        assert!(
            moved >= Duration::from_millis(50),
            "state clock moved {moved:?} in 100 ms"
        );
        assert!(micros_apart(state.clock.now_utc(), wall.now_utc()) < 5_000_000);

        let (status, body) = post(addr, PATH, r#"{"advance_ms":60000}"#).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(
            route.now_utc(),
            UtcTime::from_unix_micros(START + 60_000_000),
            "the route moves its own FakeClock"
        );
        assert!(
            micros_apart(state.clock.now_utc(), wall.now_utc()) < 5_000_000,
            "state clock jumped: {:?} vs wall {:?}",
            state.clock.now_utc(),
            wall.now_utc()
        );

        state.trigger_shutdown();
        assert_eq!(done.await.unwrap(), 0);
    }
}
