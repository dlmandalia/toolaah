//! U1.4 (M03): `Idem` claim, finish, CAS take-over, sweep, `dup_key` and `release_own` (A27) against
//! the in-memory store (04-lld/00-claim-state.md §1-§3; 04-lld/02-w2-core-bin §1 A27; 03-hld-modules §2 M03).
//! `cr108`: `claim_request` and `finish` passing the caller's `Tx` (CR-108; ADR-028).
//! `cr100`: `claim_rest` outcomes and `rest_request_hash` (CR-100).

mod cr100;
mod cr108;
mod support;

mod idem_m03 {
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::Barrier;
    use toolaah_idem::idem::{
        CLAIM_ACQUIRE_TIMEOUT, ClaimRow, ClaimState, ClaimStore, IdemService, Key, LEASE,
        LEASE_MARGIN, MAX_ATTEMPTS, MAX_KEY_LEN, SWEEP_LOCK_TIMEOUT, SWEEP_PERIOD, TASK_DEADLINE,
    };
    use toolaah_ports::{
        Claim, Error, ErrorCode, Idem, IstDate, MockIdem, MockTx, Mono, StoredResult, Tx,
    };
    use toolaah_types::{CommodityId, Money, PartyId, Qty};

    use crate::support::{Fixture, at, counting_fixture, fixture, secs, stored};

    /// Just past the 62.85 s lease, so `lease_until < now` holds.
    const PAST_LEASE: Duration = Duration::from_millis(62_851);

    fn tx() -> Box<dyn Tx> {
        // No expectations: a `commit` call from `finish` would fail the test.
        Box::new(MockTx::new())
    }

    fn row(key: &str, state: ClaimState, attempts: i32, result: Option<StoredResult>) -> ClaimRow {
        ClaimRow {
            key: Key::from(key).unwrap(),
            state,
            attempt_id: attempts,
            attempts,
            lease_until: at(LEASE),
            request_hash: None,
            result,
        }
    }

    fn code<T: std::fmt::Debug>(r: Result<T, Error>) -> ErrorCode {
        r.unwrap_err().code
    }

    /// The smallest clock step after a release; take-over needs only `lease_until < now`.
    const TICK: Duration = Duration::from_millis(1);

    fn pairs(list: &[(&str, i32)]) -> Vec<(String, i32)> {
        list.iter().map(|(k, a)| ((*k).to_owned(), *a)).collect()
    }

    fn find(f: &Fixture, key: &str) -> ClaimRow {
        f.store
            .snapshot()
            .into_iter()
            .find(|r| r.key.as_str() == key)
            .unwrap()
    }

    #[tokio::test]
    async fn at_nfr_17_a() {
        let f = fixture();
        let t0 = f.clock_now();
        let claim = f.svc.claim("wa:1", t0).await.unwrap();
        assert_eq!(
            claim,
            Claim::InProgress {
                lease: at(Duration::from_millis(62_850)),
                attempt_id: 1
            }
        );
        f.clock.advance(secs(10));
        let result = stored(200, r#"{"reply":"booked"}"#);
        f.svc
            .finish(&mut tx(), "wa:1", 1, result.clone())
            .await
            .unwrap();
        let before = f.store.snapshot();
        assert_eq!(before[0].state, ClaimState::Done);
        let again = f.svc.claim("wa:1", f.clock_now()).await.unwrap();
        assert_eq!(again, Claim::Done(result));
        assert_eq!(f.store.snapshot(), before);
    }

    #[test]
    fn at_nfr_25_a() {
        let f = fixture();
        let day = IstDate {
            year: 2026,
            month: 11,
            day: 27,
        };
        let key = |p: i64, c: i64, q: i64, m: Option<i64>, d: IstDate| {
            f.svc.dup_key(
                PartyId::new(p),
                CommodityId::new(c),
                Qty::from_e4(q),
                m.map(Money::from_paise),
                d,
            )
        };
        let base = key(1, 2, 10_000, Some(500), day);
        // Same five fields from a different message id: same key.
        assert_eq!(base, key(1, 2, 10_000, Some(500), day));
        assert_ne!(base, key(9, 2, 10_000, Some(500), day));
        assert_ne!(base, key(1, 9, 10_000, Some(500), day));
        assert_ne!(base, key(1, 2, 10_001, Some(500), day));
        assert_ne!(base, key(1, 2, 10_000, Some(501), day));
        assert_ne!(base, key(1, 2, 10_000, None, day));
        for other in [
            IstDate { year: 2027, ..day },
            IstDate { month: 12, ..day },
            IstDate { day: 28, ..day },
        ] {
            assert_ne!(base, key(1, 2, 10_000, Some(500), other));
        }
        assert_ne!(
            key(1, 2, 10_000, None, day),
            key(1, 2, 10_000, Some(0), day)
        );
        // Golden vector: sha256 of the 39 input bytes
        // 0000000000000001 0000000000000002 0000000000002710 01 00000000000001f4 000007ea 0b 1b
        // (party 1, commodity 2, qty e4 10000, premium tag 01 + 500 paise, 2026-11-27).
        assert_eq!(
            hex(&base),
            "46a6d93cb458b6ff092afbee2f1321f9b4bccefcd03981814a0d928068f5ee84"
        );
        // None premium: 31 bytes, tag 00 and no paise field.
        assert_eq!(
            hex(&key(1, 2, 10_000, None, day)),
            "380c9e4ccb20bcf273ca248643d595c8d73405b8e443bc99ecc8b3d22c1e703f"
        );
    }

    fn hex(b: &[u8; 32]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[tokio::test]
    async fn at_fr_11_a() {
        let f = fixture();
        let t0 = f.clock_now();
        f.svc.claim("open", t0).await.unwrap();
        f.svc.claim("done", t0).await.unwrap();
        f.svc
            .finish(&mut tx(), "done", 1, stored(200, "{}"))
            .await
            .unwrap();
        f.clock.advance(secs(45));
        let now = f.clock_now();
        let open = f
            .store
            .snapshot()
            .into_iter()
            .find(|r| r.key.as_str() == "open")
            .unwrap();
        assert_eq!(open.state, ClaimState::InProgress);
        assert!(open.lease_until > now);
        assert_eq!(f.svc.cas_takeover("open").await.unwrap(), None);
        assert!(matches!(
            f.svc.claim("done", now).await.unwrap(),
            Claim::Done(_)
        ));
        assert!(secs(45) < TASK_DEADLINE && TASK_DEADLINE < LEASE);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn idem_implements_port_against_mock() {
        let f = fixture();
        let idem: Arc<dyn Idem> = f.svc.clone();
        let t0 = f.clock_now();
        let first = idem.claim("k", t0).await.unwrap();
        f.clock.advance(secs(5));
        // Live-lease duplicate: same attempt and lease, nothing written.
        let before = f.store.snapshot();
        assert_eq!(idem.claim("k", f.clock_now()).await.unwrap(), first);
        assert_eq!(f.store.snapshot(), before);
        // After the lease, one take-over to attempt 2.
        f.clock.advance(PAST_LEASE);
        assert_eq!(idem.cas_takeover("k").await.unwrap(), Some(2));
        assert_eq!(idem.cas_takeover("k").await.unwrap(), None);
        // The old attempt is fenced.
        let before = f.store.snapshot();
        assert_eq!(
            code(idem.finish(&mut tx(), "k", 1, stored(200, "{}")).await),
            ErrorCode::ClaimLeaseLost
        );
        assert_eq!(f.store.snapshot(), before);
        idem.finish(&mut tx(), "k", 2, stored(200, "{}"))
            .await
            .unwrap();

        concurrent_takeover_one_winner().await;
        sweep_takes_over_then_fails().await;
    }

    /// Requirement 13: many tasks race `cas_takeover` on one expired claim; exactly one wins.
    async fn concurrent_takeover_one_winner() {
        const TASKS: usize = 4;
        for _ in 0..100 {
            let f = fixture();
            f.svc.claim("race", f.clock_now()).await.unwrap();
            f.clock.advance(PAST_LEASE);
            let barrier = Arc::new(Barrier::new(TASKS));
            let handles: Vec<_> = (0..TASKS)
                .map(|_| {
                    let (svc, barrier) = (f.svc.clone(), barrier.clone());
                    tokio::spawn(async move {
                        barrier.wait().await;
                        svc.cas_takeover("race").await.unwrap()
                    })
                })
                .collect();
            let mut got = Vec::new();
            for h in handles {
                got.push(h.await.unwrap());
            }
            assert_eq!(got.iter().filter(|g| **g == Some(2)).count(), 1, "{got:?}");
            assert_eq!(got.iter().filter(|g| g.is_none()).count(), TASKS - 1);
        }
    }

    async fn sweep_takes_over_then_fails() {
        let f = fixture();
        f.svc.claim("stuck", f.clock_now()).await.unwrap();
        f.svc.claim("done", f.clock_now()).await.unwrap();
        f.svc
            .finish(&mut tx(), "done", 1, stored(200, "{}"))
            .await
            .unwrap();
        let stuck = |f: &Fixture| {
            f.store
                .snapshot()
                .into_iter()
                .find(|r| r.key.as_str() == "stuck")
                .unwrap()
        };
        // attempts 1 -> take-over, attempts 2.
        f.clock.advance(PAST_LEASE);
        f.svc.claim("live", f.clock_now()).await.unwrap();
        assert_eq!(f.svc.sweep().await.unwrap(), 1);
        let r = stuck(&f);
        assert_eq!(
            (r.state, r.attempt_id, r.attempts),
            (ClaimState::InProgress, 2, 2)
        );
        assert_eq!(r.lease_until, f.clock_now().checked_add(LEASE).unwrap());
        // attempts 2 -> take-over, attempts 3; "live" has expired too and is taken over.
        f.clock.advance(PAST_LEASE);
        assert_eq!(f.svc.sweep().await.unwrap(), 2);
        let r = stuck(&f);
        assert_eq!(
            (r.state, r.attempt_id, r.attempts),
            (ClaimState::InProgress, 3, 3)
        );
        // attempts 3 -> FAILED with a 200 failure note.
        f.clock.advance(PAST_LEASE);
        let live = f.svc.claim("fresh", f.clock_now()).await.unwrap();
        assert_eq!(f.svc.sweep().await.unwrap(), 2);
        let r = stuck(&f);
        assert_eq!(r.state, ClaimState::Failed);
        let note = r.result.clone().unwrap();
        assert_eq!(note.http_status, Some(200));
        assert!(note.result.unwrap().starts_with('{'));
        // The failed claim replays its note; the fresh live claim was not touched.
        assert_eq!(
            f.svc.claim("stuck", f.clock_now()).await.unwrap(),
            Claim::Done(r.result.unwrap())
        );
        assert_eq!(f.svc.claim("fresh", f.clock_now()).await.unwrap(), live);
        // Nothing expired: zero.
        assert_eq!(f.svc.sweep().await.unwrap(), 0);
        let done = f
            .store
            .snapshot()
            .into_iter()
            .find(|r| r.key.as_str() == "done")
            .unwrap();
        assert_eq!(done.state, ClaimState::Done);
        assert_eq!(MAX_ATTEMPTS, 3);
    }

    #[tokio::test]
    async fn idem_errors_typed_zero_writes() {
        let f = fixture();
        let t0 = f.clock_now();
        f.svc.claim("k", t0).await.unwrap();
        f.svc.claim("d", t0).await.unwrap();
        f.svc
            .finish(&mut tx(), "d", 1, stored(200, "{}"))
            .await
            .unwrap();
        let before = f.store.snapshot();
        let long = "x".repeat(MAX_KEY_LEN + 1);
        assert_eq!(code(f.svc.claim("", t0).await), ErrorCode::Validation);
        assert_eq!(code(f.svc.claim(&long, t0).await), ErrorCode::Validation);
        assert_eq!(f.store.snapshot(), before);

        f.store.set_busy(true);
        assert_eq!(code(f.svc.claim("new", t0).await), ErrorCode::Busy);
        assert_eq!(code(f.svc.cas_takeover("k").await), ErrorCode::Busy);
        assert_eq!(code(f.svc.sweep().await), ErrorCode::Busy);
        assert_eq!(
            code(f.svc.finish(&mut tx(), "k", 1, stored(200, "{}")).await),
            ErrorCode::Busy
        );
        f.store.set_busy(false);
        assert_eq!(f.store.snapshot(), before);

        for (key, attempt) in [("k", 2), ("missing", 1), ("d", 1)] {
            assert_eq!(
                code(
                    f.svc
                        .finish(&mut tx(), key, attempt, stored(200, "{}"))
                        .await
                ),
                ErrorCode::ClaimLeaseLost,
                "{key} {attempt}"
            );
        }
        assert_eq!(f.store.snapshot(), before);

        let boom = Error::new(ErrorCode::Internal, "store down");
        f.store.fail_next(boom.clone());
        assert_eq!(f.svc.claim("new", t0).await.unwrap_err(), boom);
        f.store.fail_next(boom.clone());
        assert_eq!(f.svc.cas_takeover("k").await.unwrap_err(), boom);
        f.store.fail_next(boom.clone());
        assert_eq!(f.svc.sweep().await.unwrap_err(), boom);
        f.store.fail_next(boom.clone());
        assert_eq!(
            f.svc
                .finish(&mut tx(), "k", 1, stored(200, "{}"))
                .await
                .unwrap_err(),
            boom
        );
        assert_eq!(f.store.snapshot(), before);
    }

    #[tokio::test]
    async fn idem_key_rules() {
        let f = fixture();
        let t0 = f.clock_now();
        let max = "k".repeat(MAX_KEY_LEN);
        assert!(matches!(
            f.svc.claim(&max, t0).await.unwrap(),
            Claim::InProgress { attempt_id: 1, .. }
        ));
        let long = "x".repeat(MAX_KEY_LEN + 1);
        assert_eq!(code(f.svc.cas_takeover("").await), ErrorCode::Validation);
        assert_eq!(code(f.svc.cas_takeover(&long).await), ErrorCode::Validation);
        assert_eq!(
            code(f.svc.finish(&mut tx(), "", 1, stored(200, "{}")).await),
            ErrorCode::Validation
        );
        assert_eq!(f.svc.cas_takeover("missing").await.unwrap(), None);
    }

    #[tokio::test]
    async fn idem_replays_asked_and_failed_without_writes() {
        let f = fixture();
        let asked = stored(200, r#"{"asked":true,"q_no":7}"#);
        let failed = stored(200, r#"{"failed":true}"#);
        f.store
            .put(row("a", ClaimState::Asked, 1, Some(asked.clone())));
        f.store
            .put(row("f", ClaimState::Failed, 3, Some(failed.clone())));
        let before = f.store.snapshot();
        let now = f.clock_now();
        assert_eq!(f.svc.claim("a", now).await.unwrap(), Claim::Done(asked));
        assert_eq!(f.svc.claim("f", now).await.unwrap(), Claim::Done(failed));
        // Expired but not IN_PROGRESS: no take-over, no sweep.
        f.clock.advance(PAST_LEASE);
        assert_eq!(f.svc.cas_takeover("a").await.unwrap(), None);
        assert_eq!(f.svc.sweep().await.unwrap(), 0);
        for (key, attempt) in [("a", 1), ("f", 3)] {
            assert_eq!(
                code(
                    f.svc
                        .finish(&mut tx(), key, attempt, stored(200, "{}"))
                        .await
                ),
                ErrorCode::ClaimLeaseLost
            );
        }
        assert_eq!(f.store.snapshot(), before);
    }

    #[tokio::test]
    async fn idem_claim_never_takes_over() {
        let f = fixture();
        let first = f.svc.claim("k", f.clock_now()).await.unwrap();
        f.clock.advance(PAST_LEASE);
        let before = f.store.snapshot();
        assert_eq!(f.svc.claim("k", f.clock_now()).await.unwrap(), first);
        assert_eq!(f.store.snapshot(), before);
    }

    #[tokio::test]
    async fn idem_lease_overflow_is_validation() {
        let f = fixture();
        let end = Mono::from_duration(Duration::MAX);
        assert_eq!(code(f.svc.claim("k", end).await), ErrorCode::Validation);
        assert!(f.store.snapshot().is_empty());
        f.svc.claim("k", f.clock_now()).await.unwrap();
        f.clock.advance(Duration::MAX);
        let before = f.store.snapshot();
        assert_eq!(code(f.svc.cas_takeover("k").await), ErrorCode::Validation);
        assert_eq!(code(f.svc.sweep().await), ErrorCode::Validation);
        assert_eq!(f.store.snapshot(), before);
    }

    #[test]
    fn idem_constants() {
        assert_eq!(TASK_DEADLINE, Duration::from_millis(57_850));
        assert_eq!(LEASE_MARGIN, secs(5));
        assert_eq!(LEASE, TASK_DEADLINE + LEASE_MARGIN);
        assert_eq!(LEASE, Duration::from_millis(62_850));
        assert_eq!(MAX_ATTEMPTS, 3);
        assert_eq!(SWEEP_PERIOD, secs(10));
        assert_eq!(SWEEP_LOCK_TIMEOUT, secs(1));
        assert_eq!(CLAIM_ACQUIRE_TIMEOUT, Duration::from_millis(250));
        assert_eq!(MAX_KEY_LEN, 128);
    }

    #[test]
    fn idem_service_is_port_object() {
        fn assert_port<T: Idem + 'static>() {}
        assert_port::<IdemService>();
    }

    /// A27 (a, h): own IN_PROGRESS claims get `lease_until = now`, nothing else changes, and a
    /// take-over succeeds one tick later instead of after the 62.85 s lease.
    #[tokio::test]
    async fn idem_release_own_frees_own_claims() {
        let f = fixture();
        f.svc.claim("a", f.clock_now()).await.unwrap();
        f.svc.claim("b", f.clock_now()).await.unwrap();
        // An own claim already taken over once, carrying a result, to show no other field moves.
        let mut seeded = row("c", ClaimState::InProgress, 2, Some(stored(200, "{}")));
        seeded.lease_until = at(secs(100));
        f.store.put(seeded);
        f.clock.advance(secs(5));
        let now = f.clock_now();
        let before = f.store.snapshot();
        f.svc
            .release_own(&pairs(&[("a", 1), ("b", 1), ("c", 2)]))
            .await
            .unwrap();
        let after = f.store.snapshot();
        for (b, a) in before.iter().zip(&after) {
            assert!(a.lease_until <= now, "{}", a.key);
            assert_eq!(a.lease_until, now);
            assert_eq!(
                (a.key, a.state, a.attempt_id, a.attempts, &a.result),
                (b.key, b.state, b.attempt_id, b.attempts, &b.result)
            );
        }
        // Still inside the original lease: without the release this would be `None`.
        assert!(now < at(LEASE));
        f.clock.advance(TICK);
        assert_eq!(f.svc.cas_takeover("a").await.unwrap(), Some(2));
        assert_eq!(f.svc.cas_takeover("c").await.unwrap(), Some(3));
    }

    /// A27 (b): a claim whose `attempt_id` moved on is not touched, nor its new lease.
    #[tokio::test]
    async fn idem_release_own_skips_taken_over() {
        let f = fixture();
        f.svc.claim("k", f.clock_now()).await.unwrap();
        f.clock.advance(PAST_LEASE);
        assert_eq!(f.svc.cas_takeover("k").await.unwrap(), Some(2));
        let lease = f.clock_now().checked_add(LEASE).unwrap();
        let before = f.store.snapshot();
        f.svc.release_own(&pairs(&[("k", 1)])).await.unwrap();
        assert_eq!(f.store.snapshot(), before);
        assert_eq!(find(&f, "k").lease_until, lease);
        assert_eq!(f.svc.cas_takeover("k").await.unwrap(), None);
    }

    /// A27 (c): DONE, ASKED and FAILED rows are not touched, even with a matching `attempt_id`.
    #[tokio::test]
    async fn idem_release_own_skips_finished_rows() {
        let f = fixture();
        f.store
            .put(row("d", ClaimState::Done, 1, Some(stored(200, "{}"))));
        f.store
            .put(row("a", ClaimState::Asked, 1, Some(stored(200, "{}"))));
        f.store
            .put(row("x", ClaimState::Failed, 3, Some(stored(200, "{}"))));
        f.clock.advance(secs(5));
        let before = f.store.snapshot();
        f.svc
            .release_own(&pairs(&[("d", 1), ("a", 1), ("x", 3)]))
            .await
            .unwrap();
        assert_eq!(f.store.snapshot(), before);
        let keys = [("d", 1), ("a", 1), ("x", 3)].map(|(k, a)| (Key::from(k).unwrap(), a));
        assert_eq!(f.store.release_own(&keys, f.clock_now()).await.unwrap(), 0);
        assert_eq!(f.store.snapshot(), before);
    }

    /// A27 (d): a batch of own, taken-over and unknown keys releases only the own ones.
    #[tokio::test]
    async fn idem_release_own_mixed_batch() {
        let f = fixture();
        f.svc.claim("moved", f.clock_now()).await.unwrap();
        f.clock.advance(PAST_LEASE);
        assert_eq!(f.svc.cas_takeover("moved").await.unwrap(), Some(2));
        f.svc.claim("own", f.clock_now()).await.unwrap();
        f.clock.advance(secs(5));
        let now = f.clock_now();
        let before = f.store.snapshot();
        let batch = [("own", 1), ("moved", 1), ("unknown", 1)];
        f.svc.release_own(&pairs(&batch)).await.unwrap();
        let mut want = before.clone();
        for r in &mut want {
            if r.key.as_str() == "own" {
                r.lease_until = now;
            }
        }
        assert_eq!(f.store.snapshot(), want);
        assert_eq!(f.store.snapshot().len(), 2, "unknown key not inserted");
        // The store reports one row released for the same batch (rows affected).
        let keys = batch.map(|(k, a)| (Key::from(k).unwrap(), a));
        assert_eq!(f.store.release_own(&keys, now).await.unwrap(), 1);
    }

    /// A27 (e): empty `pairs` is `Ok(())` with no store call.
    #[tokio::test]
    async fn idem_release_own_empty_no_store_call() {
        let f = counting_fixture();
        f.svc.claim("k", f.clock_now()).await.unwrap();
        let before = f.store.snapshot();
        f.svc.release_own(&[]).await.unwrap();
        assert_eq!(f.counter.releases(), 0);
        assert_eq!(f.store.snapshot(), before);
    }

    /// A27 (f): N pairs reach the store as exactly one batched call.
    #[tokio::test]
    async fn idem_release_own_one_store_call() {
        let f = counting_fixture();
        let t0 = f.clock_now();
        for k in ["k1", "k2", "k3", "k4"] {
            f.svc.claim(k, t0).await.unwrap();
        }
        f.clock.advance(secs(5));
        let now = f.clock_now();
        f.svc
            .release_own(&pairs(&[("k1", 1), ("k2", 1), ("k3", 1), ("k4", 1)]))
            .await
            .unwrap();
        assert_eq!(f.counter.releases(), 1);
        assert!(f.store.snapshot().iter().all(|r| r.lease_until == now));
    }

    /// A27 (g): busy gives `BUSY`, `fail_next(e)` gives exactly `e`; nothing written.
    #[tokio::test]
    async fn idem_release_own_store_errors_zero_writes() {
        let f = fixture();
        f.svc.claim("k", f.clock_now()).await.unwrap();
        f.clock.advance(secs(5));
        let before = f.store.snapshot();
        f.store.set_busy(true);
        assert_eq!(
            code(f.svc.release_own(&pairs(&[("k", 1)])).await),
            ErrorCode::Busy
        );
        f.store.set_busy(false);
        assert_eq!(f.store.snapshot(), before);
        let boom = Error::new(ErrorCode::Internal, "store down");
        f.store.fail_next(boom.clone());
        assert_eq!(
            f.svc.release_own(&pairs(&[("k", 1)])).await.unwrap_err(),
            boom
        );
        assert_eq!(f.store.snapshot(), before);
    }

    /// A27 (i): an empty or over-long key fails the whole batch with `VALIDATION`, no store call.
    #[tokio::test]
    async fn idem_release_own_invalid_key_is_validation() {
        let f = counting_fixture();
        f.svc.claim("k", f.clock_now()).await.unwrap();
        f.clock.advance(secs(5));
        let before = f.store.snapshot();
        let long = "x".repeat(MAX_KEY_LEN + 1);
        for bad in ["", long.as_str()] {
            assert_eq!(
                code(f.svc.release_own(&pairs(&[("k", 1), (bad, 1)])).await),
                ErrorCode::Validation
            );
        }
        assert_eq!(f.counter.releases(), 0);
        assert_eq!(f.store.snapshot(), before);
    }

    /// A27 is idempotent: the same pairs at the same `now` leave the same rows.
    #[tokio::test]
    async fn idem_release_own_idempotent() {
        let f = fixture();
        f.svc.claim("k", f.clock_now()).await.unwrap();
        f.clock.advance(secs(5));
        let keys = [(Key::from("k").unwrap(), 1)];
        assert_eq!(f.store.release_own(&keys, f.clock_now()).await.unwrap(), 1);
        let once = f.store.snapshot();
        f.store.release_own(&keys, f.clock_now()).await.unwrap();
        assert_eq!(f.store.snapshot(), once);
        // A repeated pair still counts the row once (rows affected).
        let twice = [keys[0], keys[0]];
        assert_eq!(f.store.release_own(&twice, f.clock_now()).await.unwrap(), 1);
        f.svc
            .release_own(&pairs(&[("k", 1), ("k", 1)]))
            .await
            .unwrap();
        assert_eq!(f.store.snapshot(), once);
    }

    /// A27 (j) fence: after release and take-over, the old attempt cannot finish.
    #[tokio::test]
    async fn idem_release_own_fences_old_attempt() {
        let f = fixture();
        f.svc.claim("k", f.clock_now()).await.unwrap();
        f.clock.advance(secs(5));
        f.svc.release_own(&pairs(&[("k", 1)])).await.unwrap();
        f.clock.advance(TICK);
        assert_eq!(f.svc.cas_takeover("k").await.unwrap(), Some(2));
        let before = f.store.snapshot();
        assert_eq!(
            code(f.svc.finish(&mut tx(), "k", 1, stored(200, "{}")).await),
            ErrorCode::ClaimLeaseLost
        );
        assert_eq!(f.store.snapshot(), before);
        f.svc
            .finish(&mut tx(), "k", 2, stored(200, "{}"))
            .await
            .unwrap();
        assert_eq!(find(&f, "k").state, ClaimState::Done);
    }

    /// A27 (k): the generated `MockIdem` carries `release_own` and works through `Arc<dyn Idem>`.
    // The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err
    // fires on the `returning` closure.
    #[allow(clippy::result_large_err)]
    #[tokio::test]
    async fn idem_release_own_mock_port() {
        let mut mock = MockIdem::new();
        mock.expect_release_own()
            .withf(|p: &[(String, i32)]| p == [("k".to_owned(), 1)])
            .times(1)
            .returning(|_| Ok(()));
        let idem: Arc<dyn Idem> = Arc::new(mock);
        idem.release_own(&pairs(&[("k", 1)])).await.unwrap();
    }
}
