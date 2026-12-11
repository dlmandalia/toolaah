//! U1.75 (M29): permits cloud 2 / local 1, fail-fast `busy` and the attempt fence
//! (04-lld/00-contracts-api.md §3, ADR-015). Time moves only by `FakeClock::advance`.

mod permits {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use tokio::task::JoinHandle;
    use toolaah_ai_adapter::permits::{Grant, PermitClass, Permits, Refusal};
    use toolaah_clock::{FakeClock, UtcTime};
    use toolaah_ports::AttemptOutcome;

    /// A `left` long enough that the wait never hits its deadline in a test.
    const LONG: Duration = Duration::from_secs(30);

    fn setup() -> (FakeClock, Arc<Permits>) {
        let clock = FakeClock::new(UtcTime::from_unix_micros(1_764_000_000_000_000));
        let permits = Arc::new(Permits::new(Arc::new(clock.clone())));
        (clock, permits)
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    /// Lets spawned tasks run to their next await point (current-thread runtime).
    async fn settle() {
        for _ in 0..16 {
            tokio::task::yield_now().await;
        }
    }

    fn spawn_acquire(
        p: &Arc<Permits>,
        class: PermitClass,
        key: &str,
        attempt_id: i32,
        left: Duration,
    ) -> JoinHandle<Result<Grant, Refusal>> {
        let p = Arc::clone(p);
        let key = key.to_owned();
        tokio::spawn(async move { p.acquire(class, &key, attempt_id, left).await })
    }

    async fn grant(p: &Permits, class: PermitClass, key: &str, attempt_id: i32) -> Grant {
        match p.acquire(class, key, attempt_id, LONG).await {
            Ok(g) => g,
            Err(r) => panic!("expected a grant, got {:?}", r.outcome()),
        }
    }

    async fn refusal(
        p: &Permits,
        class: PermitClass,
        key: &str,
        attempt_id: i32,
        left: Duration,
    ) -> Refusal {
        match p.acquire(class, key, attempt_id, left).await {
            Ok(_) => panic!("expected a refusal, got a grant"),
            Err(r) => r,
        }
    }

    /// Takes the results of the finished handles and keeps the rest waiting.
    async fn finished(
        handles: &mut Vec<JoinHandle<Result<Grant, Refusal>>>,
    ) -> Vec<Result<Grant, Refusal>> {
        let mut done = Vec::new();
        let mut waiting = Vec::new();
        for h in handles.drain(..) {
            if h.is_finished() {
                done.push(h.await.unwrap());
            } else {
                waiting.push(h);
            }
        }
        *handles = waiting;
        done
    }

    #[tokio::test]
    async fn permits_at_fr_120_a() {
        let (clock, p) = setup();
        let _held_1 = grant(&p, PermitClass::Cloud, "other-1", 1).await;
        let _held_2 = grant(&p, PermitClass::Cloud, "other-2", 1).await;

        let cloud_calls = AtomicUsize::new(0);
        let local_calls = AtomicUsize::new(0);
        let cloud_provider = || {
            cloud_calls.fetch_add(1, Ordering::SeqCst);
            AttemptOutcome::Ok
        };
        let local_provider = || {
            local_calls.fetch_add(1, Ordering::SeqCst);
            AttemptOutcome::Ok
        };

        // Mini chain: a 3 s budget, cloud step first, then the local step.
        let mut outcomes = Vec::new();
        let step_1 = spawn_acquire(&p, PermitClass::Cloud, "claim-1", 1, secs(3));
        settle().await;
        clock.advance(secs(2));
        match step_1.await.unwrap() {
            Ok(_) => outcomes.push(cloud_provider()),
            Err(r) => {
                assert_eq!(r.outcome(), AttemptOutcome::Busy);
                assert_eq!(r.queue(), secs(2));
                outcomes.push(r.outcome());
            }
        }
        // 1 s of the budget is left for the local step.
        match p.acquire(PermitClass::Local, "claim-1", 1, secs(1)).await {
            Ok(g) => {
                assert_eq!(g.queue(), Duration::ZERO);
                outcomes.push(local_provider());
            }
            Err(r) => outcomes.push(r.outcome()),
        }

        assert_eq!(outcomes, vec![AttemptOutcome::Busy, AttemptOutcome::Ok]);
        assert_eq!(cloud_calls.load(Ordering::SeqCst), 0);
        assert_eq!(local_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn permits_implements_port_against_mock() {
        let (clock, p) = setup();
        assert_eq!(p.available(PermitClass::Cloud), 2);
        assert_eq!(p.available(PermitClass::Local), 1);

        // Concurrency limits under many callers.
        let mut cloud: Vec<_> = (0..5)
            .map(|i| spawn_acquire(&p, PermitClass::Cloud, &format!("c-{i}"), 1, LONG))
            .collect();
        let mut local: Vec<_> = (0..3)
            .map(|i| spawn_acquire(&p, PermitClass::Local, &format!("l-{i}"), 1, LONG))
            .collect();
        settle().await;
        let mut cloud_grants: Vec<Grant> = finished(&mut cloud)
            .await
            .into_iter()
            .map(|r| r.unwrap())
            .collect();
        let mut local_grants: Vec<Grant> = finished(&mut local)
            .await
            .into_iter()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(cloud_grants.len(), 2);
        assert_eq!(local_grants.len(), 1);
        assert_eq!(cloud.len(), 3);
        assert_eq!(local.len(), 2);
        assert_eq!(p.available(PermitClass::Cloud), 0);
        assert_eq!(p.available(PermitClass::Local), 0);
        for g in cloud_grants.iter().chain(&local_grants) {
            assert_eq!(g.queue(), Duration::ZERO);
        }

        // A waiting cloud caller gets the permit as soon as a holder drops.
        clock.advance(secs(5));
        settle().await;
        assert!(finished(&mut cloud).await.is_empty());
        drop(cloud_grants.pop());
        settle().await;
        let next = finished(&mut cloud).await;
        assert_eq!(next.len(), 1);
        let next = next.into_iter().next().unwrap().unwrap();
        assert_eq!(next.queue(), secs(5));
        assert_eq!(cloud.len(), 2);
        assert_eq!(p.available(PermitClass::Cloud), 0);

        // The local pool runs one at a time.
        drop(local_grants.pop());
        settle().await;
        let next_local = finished(&mut local).await;
        assert_eq!(next_local.len(), 1);
        assert_eq!(local.len(), 1);
        assert_eq!(p.available(PermitClass::Local), 0);
        drop(next_local);
        settle().await;
        assert_eq!(finished(&mut local).await.len(), 1);
        for h in cloud.drain(..).chain(local.drain(..)) {
            h.abort();
        }
        settle().await;

        // `busy` at the `left - 1.0 s` line, with both cloud permits held.
        assert_eq!(p.available(PermitClass::Cloud), 0);
        for left in [Duration::from_millis(1000), Duration::from_millis(500)] {
            let r = refusal(&p, PermitClass::Cloud, "edge", 1, left).await;
            assert_eq!(r.outcome(), AttemptOutcome::Busy);
            assert_eq!(r.queue(), Duration::ZERO);
        }
        let edge = spawn_acquire(&p, PermitClass::Cloud, "edge", 1, secs(3));
        settle().await;
        clock.advance(Duration::from_millis(1999));
        settle().await;
        assert!(!edge.is_finished());
        clock.advance(Duration::from_millis(1));
        let r = edge.await.unwrap().unwrap_err();
        assert_eq!(r.outcome(), AttemptOutcome::Busy);
        assert_eq!(r.queue(), secs(2));

        // A lower attempt id is refused with the port's `Fenced`.
        let _high = grant(&p, PermitClass::Local, "fenced", 2).await;
        let r = refusal(&p, PermitClass::Local, "fenced", 1, LONG).await;
        assert_eq!(r.outcome(), AttemptOutcome::Fenced);
    }

    #[tokio::test]
    async fn permits_errors_typed_zero_writes() {
        let (clock, p) = setup();

        // Lower id: `fenced`, no permit taken, stored id unchanged.
        let g5 = grant(&p, PermitClass::Cloud, "k", 5).await;
        assert_eq!(p.available(PermitClass::Cloud), 1);
        let r = refusal(&p, PermitClass::Cloud, "k", 4, LONG).await;
        assert_eq!(r.outcome(), AttemptOutcome::Fenced);
        assert_eq!(r.queue(), Duration::ZERO);
        assert_eq!(p.available(PermitClass::Cloud), 1);
        assert!(!g5.is_superseded());

        // Equal id is allowed.
        let g5b = grant(&p, PermitClass::Cloud, "k", 5).await;
        assert!(!g5.is_superseded());
        assert!(!g5b.is_superseded());
        drop(g5b);
        assert_eq!(p.available(PermitClass::Cloud), 1);

        // Higher id supersedes the live lower grant.
        let g6 = grant(&p, PermitClass::Cloud, "k", 6).await;
        assert!(g5.is_superseded());
        assert!(!g6.is_superseded());
        tokio::select! {
            biased;
            () = g5.superseded() => {}
            () = settle() => panic!("superseded() did not resolve"),
        }
        tokio::select! {
            biased;
            () = g6.superseded() => panic!("the highest grant was superseded"),
            () = settle() => {}
        }
        assert_eq!(p.available(PermitClass::Cloud), 0);
        drop(g5);
        assert_eq!(p.available(PermitClass::Cloud), 1);
        let held = grant(&p, PermitClass::Cloud, "other", 1).await;
        assert_eq!(p.available(PermitClass::Cloud), 0);

        // A waiting lower call ends `fenced` when a higher id arrives.
        let low = spawn_acquire(&p, PermitClass::Cloud, "w", 1, LONG);
        settle().await;
        clock.advance(secs(3));
        settle().await;
        assert!(!low.is_finished());
        let high = spawn_acquire(&p, PermitClass::Cloud, "w", 2, LONG);
        settle().await;
        let r = low.await.unwrap().unwrap_err();
        assert_eq!(r.outcome(), AttemptOutcome::Fenced);
        assert_eq!(r.queue(), secs(3));
        assert_eq!(p.available(PermitClass::Cloud), 0);

        // A cancelled wait leaves the pool unchanged and takes no permit later.
        high.abort();
        settle().await;
        assert_eq!(p.available(PermitClass::Cloud), 0);
        drop(held);
        settle().await;
        assert_eq!(p.available(PermitClass::Cloud), 1);

        // After `busy` the pool is unchanged.
        let held = grant(&p, PermitClass::Cloud, "other", 1).await;
        let r = refusal(&p, PermitClass::Cloud, "b", 1, secs(1)).await;
        assert_eq!(r.outcome(), AttemptOutcome::Busy);
        assert_eq!(p.available(PermitClass::Cloud), 0);
        drop(held);
        drop(g6);
        assert_eq!(p.available(PermitClass::Cloud), 2);

        // Fence entries untouched for 600 s are dropped on the next acquire.
        let before = p.fence_len();
        assert!(before >= 4);
        clock.advance(secs(601));
        drop(grant(&p, PermitClass::Local, "fresh", 1).await);
        assert_eq!(p.fence_len(), 1);
        // A removed key behaves as new: a low id is allowed again.
        drop(grant(&p, PermitClass::Cloud, "k", 1).await);
    }
}
