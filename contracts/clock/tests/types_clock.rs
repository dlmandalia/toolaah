// U0.8 visible tests. Full names are `types_clock::<name>` so the issue's
// `cargo nextest run --workspace -E 'test(/types_clock/)'` selects them once U0.9 adds the workspace.

mod types_clock {
    use std::future::Future;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Poll, Wake, Waker};
    use std::thread::{self, Thread};
    use std::time::Duration;
    use toolaah_clock::*;

    struct CountWaker(AtomicUsize);

    impl Wake for CountWaker {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn ist(year: i32, month: u8, day: u8) -> IstDate {
        IstDate { year, month, day }
    }

    // 2026-11-27T18:29:59Z = 23:59:59 IST.
    const START_MICROS: i64 = 1_795_804_199_000_000;

    #[test]
    fn fake_clock_advance() {
        let clock = FakeClock::new(UtcTime::from_unix_micros(START_MICROS));
        let shared: Arc<dyn Clock> = Arc::new(clock.clone());
        assert_eq!(clock.today_ist(), ist(2026, 11, 27));
        assert_eq!(clock.monotonic(), Mono::from_duration(Duration::ZERO));

        let deadline = clock
            .monotonic()
            .checked_add(Duration::from_secs(1))
            .unwrap();
        let mut sleep = shared.sleep_until(deadline);
        let counter = Arc::new(CountWaker(AtomicUsize::new(0)));
        let waker = Waker::from(counter.clone());
        let mut cx = Context::from_waker(&waker);
        assert_eq!(sleep.as_mut().poll(&mut cx), Poll::Pending);
        assert_eq!(counter.0.load(Ordering::SeqCst), 0);

        let utc_before = clock.now_utc();
        let mono_before = clock.monotonic();
        clock.advance(Duration::from_secs(1));
        assert!(counter.0.load(Ordering::SeqCst) >= 1);
        assert_eq!(sleep.as_mut().poll(&mut cx), Poll::Ready(()));
        assert_eq!(
            clock.now_utc().unix_micros() - utc_before.unix_micros(),
            1_000_000
        );
        assert_eq!(
            clock.monotonic().as_duration() - mono_before.as_duration(),
            Duration::from_secs(1)
        );
        assert_eq!(clock.today_ist(), ist(2026, 11, 28));

        // A clone shares state.
        assert_eq!(shared.now_utc(), clock.now_utc());
        assert_eq!(shared.monotonic(), clock.monotonic());
        assert_eq!(shared.today_ist(), ist(2026, 11, 28));

        // set moves wall time only.
        let mono = clock.monotonic();
        clock.set(UtcTime::from_unix_micros(0));
        assert_eq!(clock.now_utc(), UtcTime::from_unix_micros(0));
        assert_eq!(shared.now_utc(), UtcTime::from_unix_micros(0));
        assert_eq!(clock.monotonic(), mono);
        assert_eq!(clock.today_ist(), ist(1970, 1, 1));
    }

    #[test]
    fn ist_date_edges() {
        let at = |micros: i64| FakeClock::new(UtcTime::from_unix_micros(micros)).today_ist();
        // 1969-12-31T18:29:59.999999Z = 23:59:59.999999 IST.
        assert_eq!(at(-19_800_000_001), ist(1969, 12, 31));
        assert_eq!(at(-19_800_000_000), ist(1970, 1, 1));
        // 2024-02-29T00:00:00Z.
        assert_eq!(at(1_709_164_800_000_000), ist(2024, 2, 29));
        // 2000-03-01T00:00:00Z.
        assert_eq!(at(951_868_800_000_000), ist(2000, 3, 1));
    }

    struct ThreadWaker(Thread);

    impl Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    fn block_on<F: Future>(fut: F) -> F::Output {
        let mut fut = std::pin::pin!(fut);
        let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
        let mut cx = Context::from_waker(&waker);
        loop {
            if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
                return out;
            }
            thread::park();
        }
    }

    #[test]
    fn system_clock_sleep_until() {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let deadline = clock
            .monotonic()
            .checked_add(Duration::from_millis(20))
            .unwrap();
        block_on(clock.sleep_until(deadline));
        assert!(clock.monotonic() >= deadline);
        assert!(clock.now_utc().unix_micros() > START_MICROS - 400 * 86_400 * 1_000_000);
    }

    #[test]
    fn system_clock_dropped_sleep_releases_waker() {
        let clock = SystemClock::new();
        let deadline = clock
            .monotonic()
            .checked_add(Duration::from_secs(60))
            .unwrap();
        let counter = Arc::new(CountWaker(AtomicUsize::new(0)));
        let waker = Waker::from(Arc::clone(&counter));
        let mut sleep = clock.sleep_until(deadline);
        assert!(
            sleep
                .as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );
        drop(waker);
        drop(sleep);
        // Cancelling must end the helper thread now, not after 60 s.
        for _ in 0..200 {
            if Arc::strong_count(&counter) == 1 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(Arc::strong_count(&counter), 1);
        assert_eq!(counter.0.load(Ordering::SeqCst), 0);
    }
}
