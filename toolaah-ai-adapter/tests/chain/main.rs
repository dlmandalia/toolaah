//! U1.74 (M29): the provider chain with its shared cloud window, per-position
//! caps, the 1.0 s skip rule and the local deadline (04-lld/00-contracts-api
//! §3, 04-lld/01-budgets-edge row M29, FR-120). Fake providers on a fake
//! clock; nothing here waits in real time.

mod support;

mod chain {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::Duration;

    use toolaah_ai_adapter::chain::{CallFailure, ChainAdapter, ChainProvider, ProviderKind};
    use toolaah_ports::{
        AiAdapter, AttemptOutcome, ChainStep, Clock, ErrorCode, ExtractAttempt, ExtractRequest,
        ExtractResponse, ExtractStatus, Mono, UtcTime,
    };

    use crate::support::{Behave, FakeClock, FakeProvider, drive};

    const JSON_B: &str = r#"{"intent":"buy","qty":5}"#;
    const MODEL_B: &str = "claude-haiku-test";

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn mono(n: u64) -> Mono {
        Mono::from_duration(ms(n))
    }

    fn clock() -> FakeClock {
        FakeClock::new(UtcTime::from_unix_micros(1_800_000_000_000_000))
    }

    fn fail(after: u64, failure: CallFailure) -> Behave {
        Behave::Fail {
            after: ms(after),
            failure,
        }
    }

    fn ok_b(after: u64) -> Behave {
        Behave::Ok {
            after: ms(after),
            json: JSON_B,
            model: MODEL_B,
        }
    }

    fn request(
        chain: &[(&str, Option<u32>)],
        cloud_window_ms: u32,
        local_deadline_ms: u32,
    ) -> ExtractRequest {
        let mut req = ExtractRequest::default();
        req.job = "wa_intent".to_owned();
        req.claim_key = "wa:1".to_owned();
        req.attempt_id = 1;
        req.chain = chain
            .iter()
            .map(|(p, cap)| ChainStep::new(*p, *cap))
            .collect();
        req.cloud_window_ms = cloud_window_ms;
        req.local_deadline_ms = local_deadline_ms;
        req
    }

    fn adapter(clock: &FakeClock, providers: &[(&str, &Arc<FakeProvider>)]) -> ChainAdapter {
        let map: HashMap<String, Arc<dyn ChainProvider>> = providers
            .iter()
            .map(|(name, p)| ((*name).to_owned(), Arc::clone(*p) as Arc<dyn ChainProvider>))
            .collect();
        ChainAdapter::new(Arc::new(clock.clone()) as Arc<dyn Clock>, map)
    }

    fn outcomes(resp: &ExtractResponse) -> Vec<(String, AttemptOutcome)> {
        resp.attempts
            .iter()
            .map(|a| (a.provider.clone(), a.outcome))
            .collect()
    }

    /// AT-FR-120-a: step 1 errors at 3 s, step 2 gets the rest of the window;
    /// each fall-through is recorded. Second case: the cloud steps fail and
    /// the local step runs on its own deadline.
    #[test]
    fn at_fr_120_a() {
        let c = clock();
        let a = FakeProvider::new(ProviderKind::Cloud, fail(3000, CallFailure::Error), &c);
        let b = FakeProvider::new(ProviderKind::Cloud, ok_b(200), &c);
        let ad = adapter(&c, &[("A", &a), ("B", &b)]);
        let resp = drive(
            &c,
            ad.extract(request(&[("A", Some(3000)), ("B", None)], 5450, 8000)),
        )
        .unwrap_or_else(|e| panic!("extract failed: {e:?}"));

        assert_eq!(resp.status, ExtractStatus::Ok);
        assert_eq!(resp.provider.as_deref(), Some("B"));
        assert_eq!(resp.model.as_deref(), Some(MODEL_B));
        assert_eq!(resp.json.as_deref(), Some(JSON_B));
        assert_eq!(resp.attempts.len(), 2);
        assert_eq!(
            resp.attempts[0],
            ExtractAttempt::new("A", AttemptOutcome::Error, 3000)
        );
        assert_eq!(resp.attempts[1].provider, "B");
        assert_eq!(resp.attempts[1].outcome, AttemptOutcome::Ok);
        assert_eq!(resp.attempts[1].ms, 200);
        assert_eq!(a.seen(), vec![(mono(0), mono(3000))]);
        let (b_start, b_deadline) = b.seen()[0];
        assert_eq!(b_start, mono(3000));
        assert_eq!(b_deadline.as_duration() - b_start.as_duration(), ms(2450));
        assert_eq!(resp.latency_ms, 3200);

        // A errors, B times out at the window end, local C succeeds.
        let c = clock();
        let a = FakeProvider::new(ProviderKind::Cloud, fail(3000, CallFailure::Error), &c);
        let b = FakeProvider::new(ProviderKind::Cloud, Behave::Hang, &c);
        let local = FakeProvider::new(
            ProviderKind::Local,
            Behave::Ok {
                after: ms(1500),
                json: r#"{"intent":"sell"}"#,
                model: "qwen-test",
            },
            &c,
        );
        let ad = adapter(&c, &[("A", &a), ("B", &b), ("C", &local)]);
        let req = request(&[("A", Some(3000)), ("B", None), ("C", None)], 5450, 8000);
        let resp = drive(&c, ad.extract(req)).unwrap_or_else(|e| panic!("extract failed: {e:?}"));

        assert_eq!(resp.status, ExtractStatus::Ok);
        assert_eq!(resp.provider.as_deref(), Some("C"));
        assert_eq!(resp.model.as_deref(), Some("qwen-test"));
        assert_eq!(resp.json.as_deref(), Some(r#"{"intent":"sell"}"#));
        assert_eq!(
            resp.attempts,
            vec![
                ExtractAttempt::new("A", AttemptOutcome::Error, 3000),
                ExtractAttempt::new("B", AttemptOutcome::Timeout, 2450),
                ExtractAttempt::new("C", AttemptOutcome::Ok, 1500),
            ]
        );
        let (c_start, c_deadline) = local.seen()[0];
        assert_eq!(c_start, mono(5450));
        assert_eq!(c_deadline.as_duration() - c_start.as_duration(), ms(8000));
    }

    /// AT-NFR-1-a: with providers that never finish, the cloud attempts stay
    /// inside `cloud_window_ms`, the local step stops at `local_deadline_ms`,
    /// and the whole call is bounded by their sum.
    #[test]
    fn at_nfr_1_a() {
        let c = clock();
        let a = FakeProvider::new(ProviderKind::Cloud, Behave::Hang, &c);
        let b = FakeProvider::new(ProviderKind::Cloud, Behave::Hang, &c);
        let local = FakeProvider::new(ProviderKind::Local, Behave::Hang, &c);
        let ad = adapter(&c, &[("A", &a), ("B", &b), ("C", &local)]);
        let req = request(
            &[("A", Some(3000)), ("B", None), ("C", Some(10))],
            5450,
            8000,
        );
        let resp = drive(&c, ad.extract(req)).unwrap_or_else(|e| panic!("extract failed: {e:?}"));

        assert_eq!(resp.status, ExtractStatus::Exhausted);
        let cloud_ms: u32 = resp.attempts[..2].iter().map(|a| a.ms).sum();
        assert!(cloud_ms <= 5450, "cloud attempts used {cloud_ms} ms");
        assert_eq!(
            resp.attempts,
            vec![
                ExtractAttempt::new("A", AttemptOutcome::Timeout, 3000),
                ExtractAttempt::new("B", AttemptOutcome::Timeout, 2450),
                ExtractAttempt::new("C", AttemptOutcome::Timeout, 8000),
            ]
        );
        assert!(
            resp.latency_ms <= 5450 + 8000,
            "latency {}",
            resp.latency_ms
        );
        assert_eq!(resp.queue_ms, 0);
    }

    /// Skip rule: less than 1.0 s left in the window skips the step without
    /// calling it; exactly 1.0 s left still runs it.
    #[test]
    fn chain_skip_rule() {
        let c = clock();
        let a = FakeProvider::new(ProviderKind::Cloud, fail(4451, CallFailure::Limit), &c);
        let b = FakeProvider::new(ProviderKind::Cloud, ok_b(100), &c);
        let ad = adapter(&c, &[("A", &a), ("B", &b)]);
        let resp = drive(
            &c,
            ad.extract(request(&[("A", None), ("B", None)], 5450, 0)),
        )
        .unwrap_or_else(|e| panic!("extract failed: {e:?}"));
        assert_eq!(resp.status, ExtractStatus::Exhausted);
        assert_eq!(
            resp.attempts,
            vec![
                ExtractAttempt::new("A", AttemptOutcome::Limit, 4451),
                ExtractAttempt::new("B", AttemptOutcome::Skipped, 0),
            ]
        );
        assert_eq!(b.calls(), 0);

        let c = clock();
        let a = FakeProvider::new(ProviderKind::Cloud, fail(4450, CallFailure::Limit), &c);
        let b = FakeProvider::new(ProviderKind::Cloud, ok_b(100), &c);
        let ad = adapter(&c, &[("A", &a), ("B", &b)]);
        let resp = drive(
            &c,
            ad.extract(request(&[("A", None), ("B", None)], 5450, 0)),
        )
        .unwrap_or_else(|e| panic!("extract failed: {e:?}"));
        assert_eq!(resp.status, ExtractStatus::Ok);
        assert_eq!(b.calls(), 1);
        assert_eq!(b.seen(), vec![(mono(4450), mono(5450))]);
        assert_eq!(
            outcomes(&resp),
            vec![
                ("A".to_owned(), AttemptOutcome::Limit),
                ("B".to_owned(), AttemptOutcome::Ok)
            ]
        );
    }

    /// Unused cap time stays in the window for later steps.
    #[test]
    fn chain_window_carries_unused_time() {
        let c = clock();
        let a = FakeProvider::new(ProviderKind::Cloud, fail(500, CallFailure::Invalid), &c);
        let b = FakeProvider::new(ProviderKind::Cloud, ok_b(100), &c);
        let ad = adapter(&c, &[("A", &a), ("B", &b)]);
        let resp = drive(
            &c,
            ad.extract(request(&[("A", Some(3000)), ("B", None)], 5450, 0)),
        )
        .unwrap_or_else(|e| panic!("extract failed: {e:?}"));
        assert_eq!(resp.status, ExtractStatus::Ok);
        assert_eq!(a.seen(), vec![(mono(0), mono(3000))]);
        assert_eq!(b.seen(), vec![(mono(500), mono(5450))]);
    }

    /// Exhausted: every step fails, no output, one attempt per step.
    #[test]
    fn chain_exhausted() {
        let c = clock();
        let a = FakeProvider::new(ProviderKind::Cloud, fail(100, CallFailure::Limit), &c);
        let b = FakeProvider::new(ProviderKind::Cloud, fail(200, CallFailure::Invalid), &c);
        let local = FakeProvider::new(ProviderKind::Local, fail(300, CallFailure::Error), &c);
        let ad = adapter(&c, &[("A", &a), ("B", &b), ("C", &local)]);
        let req = request(&[("A", Some(3000)), ("B", None), ("C", None)], 5450, 8000);
        let resp = drive(&c, ad.extract(req)).unwrap_or_else(|e| panic!("extract failed: {e:?}"));

        let mut want = ExtractResponse::new(ExtractStatus::Exhausted, 600, 0);
        want.attempts = vec![
            ExtractAttempt::new("A", AttemptOutcome::Limit, 100),
            ExtractAttempt::new("B", AttemptOutcome::Invalid, 200),
            ExtractAttempt::new("C", AttemptOutcome::Error, 300),
        ];
        assert_eq!(resp, want);
        assert_eq!(resp.json, None);
        assert_eq!(resp.provider, None);
        assert_eq!(resp.model, None);
    }

    /// A local step with `local_deadline_ms == 0` is skipped, not called.
    #[test]
    fn chain_local_zero_deadline_skipped() {
        let c = clock();
        let a = FakeProvider::new(ProviderKind::Cloud, fail(100, CallFailure::Error), &c);
        let local = FakeProvider::new(ProviderKind::Local, ok_b(10), &c);
        let ad = adapter(&c, &[("A", &a), ("C", &local)]);
        let resp = drive(
            &c,
            ad.extract(request(&[("A", None), ("C", None)], 5450, 0)),
        )
        .unwrap_or_else(|e| panic!("extract failed: {e:?}"));
        assert_eq!(resp.status, ExtractStatus::Exhausted);
        assert_eq!(
            resp.attempts,
            vec![
                ExtractAttempt::new("A", AttemptOutcome::Error, 100),
                ExtractAttempt::new("C", AttemptOutcome::Skipped, 0),
            ]
        );
        assert_eq!(local.calls(), 0);
    }

    /// The adapter is the M29 port: used as `Arc<dyn AiAdapter>`, the first
    /// `ok` stops the chain and later steps are neither called nor listed.
    #[test]
    fn chain_implements_port_against_mock() {
        let c = clock();
        let a = FakeProvider::new(ProviderKind::Cloud, ok_b(700), &c);
        let b = FakeProvider::new(ProviderKind::Cloud, ok_b(1), &c);
        let local = FakeProvider::new(ProviderKind::Local, ok_b(1), &c);
        let port: Arc<dyn AiAdapter> =
            Arc::new(adapter(&c, &[("A", &a), ("B", &b), ("C", &local)]));
        let req = request(&[("A", Some(3000)), ("B", None), ("C", None)], 5450, 8000);
        let resp = drive(&c, port.extract(req)).unwrap_or_else(|e| panic!("extract failed: {e:?}"));

        let mut want = ExtractResponse::new(ExtractStatus::Ok, 700, 0);
        want.json = Some(JSON_B.to_owned());
        want.provider = Some("A".to_owned());
        want.model = Some(MODEL_B.to_owned());
        want.attempts = vec![ExtractAttempt::new("A", AttemptOutcome::Ok, 700)];
        assert_eq!(resp, want);
        assert_eq!(resp.queue_ms, 0);
        assert_eq!((a.calls(), b.calls(), local.calls()), (1, 0, 0));
    }

    /// Every invalid chain is a typed `Validation` error and no provider is
    /// called.
    #[test]
    fn chain_errors_typed_zero_writes() {
        let c = clock();
        let a = FakeProvider::new(ProviderKind::Cloud, ok_b(1), &c);
        let b = FakeProvider::new(ProviderKind::Cloud, ok_b(1), &c);
        let l1 = FakeProvider::new(ProviderKind::Local, ok_b(1), &c);
        let l2 = FakeProvider::new(ProviderKind::Local, ok_b(1), &c);
        let ad = adapter(&c, &[("A", &a), ("B", &b), ("L1", &l1), ("L2", &l2)]);

        type Case<'a> = (&'a str, Vec<(&'a str, Option<u32>)>);
        let cases: Vec<Case> = vec![
            ("empty chain", vec![]),
            (
                "five steps",
                vec![
                    ("A", None),
                    ("B", None),
                    ("A", None),
                    ("B", None),
                    ("L1", None),
                ],
            ),
            ("empty provider", vec![("", None)]),
            ("unknown provider", vec![("A", Some(3000)), ("Z", None)]),
            ("zero cap", vec![("A", Some(0)), ("B", None)]),
            ("local before cloud", vec![("L1", None), ("A", None)]),
            ("two locals", vec![("A", None), ("L1", None), ("L2", None)]),
        ];
        for (name, chain) in cases {
            match drive(&c, ad.extract(request(&chain, 5450, 8000))) {
                Err(e) => assert_eq!(e.code, ErrorCode::Validation, "{name}: {e:?}"),
                Ok(resp) => panic!("{name}: expected Validation, got {resp:?}"),
            }
        }
        assert_eq!((a.calls(), b.calls(), l1.calls(), l2.calls()), (0, 0, 0, 0));
        assert_eq!(c.monotonic(), mono(0));
    }
}
