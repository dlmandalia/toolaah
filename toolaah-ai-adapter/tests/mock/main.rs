//! U1.79 (M29): the deterministic `mock` provider step, driven by committed
//! fixtures and a fake clock. Nothing here calls the network or waits in real
//! time.

mod support;

mod mock {
    use std::collections::HashMap;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::task::Poll;
    use std::time::Duration;

    use toolaah_ai_adapter::chain::{CallFailure, CallOk, ChainAdapter, ProviderKind};
    use toolaah_ai_adapter::mock::{
        MODEL, MockError, MockProvider, PROVIDER_NAME, StepFailure, StepProvider, StepReply,
        StepResult, chain_steps, check_chain_role, fixture_key,
    };
    use toolaah_ports::{
        AiAdapter, AttemptOutcome, ChainStep, Clock, ErrorCode, ExtractRequest, ExtractStatus,
        Mono, UtcTime,
    };

    use crate::support::{FakeClock, Scratch, fixture_root, poll_once, snapshot};

    const GOLDEN_KEY: &str = "678e408958d2989f670c76ac794d315db7cb04b1342421acb70dcba81b4d5d8e";

    fn clock() -> FakeClock {
        FakeClock::new(UtcTime::from_unix_micros(1_795_000_000_000_000))
    }

    fn request(job: &str, case: &str) -> ExtractRequest {
        let mut req = ExtractRequest::default();
        req.job = job.to_owned();
        req.prompt_ver = "v1".to_owned();
        req.input = format!("{{\"case\":\"{case}\"}}");
        req
    }

    fn provider(name: &str, clock: &FakeClock, root: PathBuf) -> MockProvider {
        MockProvider::new(name, Arc::new(clock.clone()) as Arc<dyn Clock>, root).unwrap()
    }

    fn at(ms: u64) -> Mono {
        Mono::from_duration(Duration::from_millis(ms))
    }

    fn failure(outcome: AttemptOutcome, ms: u32) -> StepResult {
        Err(StepFailure { outcome, ms })
    }

    fn reply(json: &str, ms: u32) -> StepResult {
        Ok(StepReply {
            json: json.to_owned(),
            model: MODEL.to_owned(),
            ms,
        })
    }

    /// Runs the chain by name, stopping at the first reply. Names no mock type.
    async fn run_chain(
        providers: &HashMap<String, Arc<dyn StepProvider>>,
        chain: &[&str],
        req: &ExtractRequest,
        deadline: Mono,
    ) -> (Vec<AttemptOutcome>, Option<StepReply>) {
        let mut outcomes = Vec::new();
        for name in chain {
            match providers[*name].call(req, deadline).await {
                Ok(r) => {
                    outcomes.push(AttemptOutcome::Ok);
                    return (outcomes, Some(r));
                }
                Err(f) => outcomes.push(f.outcome),
            }
        }
        (outcomes, None)
    }

    #[tokio::test]
    async fn at_fr_13_a() {
        let clock = clock();
        let empty = Scratch::new("fr13");
        let mut providers: HashMap<String, Arc<dyn StepProvider>> = HashMap::new();
        for name in ["mock:timeout", "mock:ok"] {
            let p = provider(name, &clock, empty.0.clone());
            assert_eq!(p.name(), name);
            providers.insert(name.to_owned(), Arc::new(p));
        }
        let req = request("wa_intent", "ok");
        let deadline = at(5_000);

        let (outcomes, got) =
            run_chain(&providers, &["mock:timeout", "mock:ok"], &req, deadline).await;
        assert_eq!(outcomes, vec![AttemptOutcome::Timeout, AttemptOutcome::Ok]);
        let got = got.unwrap();
        assert_eq!(got.model, "mock");
        assert_eq!(got.json, "{}");

        let (outcomes, got) =
            run_chain(&providers, &["mock:ok", "mock:timeout"], &req, deadline).await;
        assert_eq!(outcomes, vec![AttemptOutcome::Ok]);
        assert!(got.is_some());
    }

    #[tokio::test]
    async fn mock_implements_port_against_mock() {
        let clock = clock();
        let p = provider(PROVIDER_NAME, &clock, fixture_root());
        assert_eq!(p.name(), "mock");
        let deadline = at(5_000);

        let cases = [
            ("ok", reply(r#"{"intent":"buy","qty":5}"#, 0)),
            ("timeout", failure(AttemptOutcome::Timeout, 0)),
            ("limit", failure(AttemptOutcome::Limit, 0)),
            ("error", failure(AttemptOutcome::Error, 0)),
            ("invalid", failure(AttemptOutcome::Invalid, 0)),
        ];
        for (case, want) in cases {
            let req = request("wa_intent", case);
            let first = p.call(&req, deadline).await;
            assert_eq!(first, want, "case {case}");
            let second = p.call(&req, deadline).await;
            assert_eq!(second, first, "case {case} repeat");
        }
    }

    #[test]
    fn mock_golden_key() {
        let key = fixture_key(
            "wa_intent",
            "v1",
            "{\"b\":[2,{\"d\":1,\"c\":0}],\"a\":\"x\"}",
        );
        assert_eq!(key.as_deref(), Some(GOLDEN_KEY));
        let reordered = fixture_key(
            "wa_intent",
            "v1",
            "{ \"a\" : \"x\",\n  \"b\" : [ 2, { \"c\": 0, \"d\": 1 } ] }",
        );
        assert_eq!(reordered.as_deref(), Some(GOLDEN_KEY));
        // Array order is kept, so a swapped array is a different key.
        let swapped = fixture_key(
            "wa_intent",
            "v1",
            "{\"a\":\"x\",\"b\":[{\"c\":0,\"d\":1},2]}",
        );
        assert_ne!(swapped.as_deref(), Some(GOLDEN_KEY));
        assert_eq!(fixture_key("wa_intent", "v1", "[1]"), None);
        assert_eq!(fixture_key("wa_intent", "v1", "nope"), None);
    }

    #[tokio::test]
    async fn mock_fail_closed() {
        let clock = clock();
        let p = provider("mock", &clock, fixture_root());
        let deadline = at(5_000);
        let invalid = failure(AttemptOutcome::Invalid, 0);

        for case in ["missing", "not_json", "unknown_field", "ok_no_json"] {
            let req = request("wa_intent", case);
            assert_eq!(p.call(&req, deadline).await, invalid, "case {case}");
        }
        for input in ["[1]", "nope"] {
            let mut req = request("wa_intent", "ok");
            req.input = input.to_owned();
            assert_eq!(p.call(&req, deadline).await, invalid, "input {input}");
        }
        for job in ["", "WA_INTENT", "other_job"] {
            let req = request(job, "ok");
            assert_eq!(p.call(&req, deadline).await, invalid, "job {job:?}");
        }
    }

    #[test]
    fn mock_fake_clock_delay() {
        let clock = clock();
        let p = provider("mock", &clock, fixture_root());
        let req = request("wa_intent", "delay");

        let mut fut = p.call(&req, at(5_000));
        assert!(poll_once(&mut fut).is_pending());
        clock.advance(Duration::from_millis(1_499));
        assert!(poll_once(&mut fut).is_pending());
        clock.advance(Duration::from_millis(1));
        assert_eq!(
            poll_once(&mut fut),
            Poll::Ready(reply(r#"{"intent":"sell"}"#, 1_500))
        );

        let start = clock.monotonic().as_duration().as_millis() as u64;
        let mut fut = p.call(&req, at(start + 1_000));
        assert!(poll_once(&mut fut).is_pending());
        clock.advance(Duration::from_millis(999));
        assert!(poll_once(&mut fut).is_pending());
        clock.advance(Duration::from_millis(1));
        assert_eq!(
            poll_once(&mut fut),
            Poll::Ready(failure(AttemptOutcome::Timeout, 1_000))
        );
    }

    #[tokio::test]
    async fn mock_path_safety() {
        let clock = clock();
        let base = Scratch::new("paths");
        let root = base.0.join("root");
        let ok = "{\"outcome\":\"ok\",\"json\":{}}";
        let input = "{\"case\":\"ok\"}";
        let evil = fixture_key("evil", "v1", input).unwrap();
        let dotdot = fixture_key("../evil", "v1", input).unwrap();
        fs::create_dir_all(root.join("evil")).unwrap();
        fs::create_dir_all(base.0.join("evil")).unwrap();
        fs::write(root.join("evil").join(format!("{evil}.json")), ok).unwrap();
        fs::write(base.0.join("evil").join(format!("{dotdot}.json")), ok).unwrap();
        let before = snapshot(&base.0);

        let p = provider("mock", &clock, root);
        for job in ["evil", "../evil"] {
            let req = request(job, "ok");
            assert_eq!(
                p.call(&req, at(5_000)).await,
                failure(AttemptOutcome::Invalid, 0),
                "job {job}"
            );
        }
        assert_eq!(snapshot(&base.0), before);
    }

    #[tokio::test]
    async fn mock_forced_names() {
        let clock = clock();
        let empty = Scratch::new("forced");
        let deadline = at(5_000);
        let req = request("wa_intent", "ok");
        let cases = [
            ("mock:ok", reply("{}", 0)),
            ("mock:timeout", failure(AttemptOutcome::Timeout, 0)),
            ("mock:limit", failure(AttemptOutcome::Limit, 0)),
            ("mock:error", failure(AttemptOutcome::Error, 0)),
            ("mock:invalid", failure(AttemptOutcome::Invalid, 0)),
        ];
        for (name, want) in cases {
            let p = provider(name, &clock, empty.0.clone());
            assert_eq!(p.name(), name);
            assert_eq!(p.call(&req, deadline).await, want, "name {name}");
        }

        let root = || empty.0.clone();
        let shared: Arc<dyn Clock> = Arc::new(clock.clone());
        assert!(matches!(
            MockProvider::new("mock:bogus", shared.clone(), root()),
            Err(MockError::UnknownOutcome(s)) if s == "mock:bogus"
        ));
        assert!(matches!(
            MockProvider::new("mockx", shared.clone(), root()),
            Err(MockError::NotMock(s)) if s == "mockx"
        ));
        assert!(matches!(
            MockProvider::new("openai:gpt-6-luna", shared, root()),
            Err(MockError::NotMock(_))
        ));
    }

    #[test]
    fn mock_role_gate() {
        assert_eq!(
            check_chain_role(["openai:gpt-6-luna", "mock"], false),
            Err(MockError::MockOutsideTestRole {
                provider: "mock".to_owned()
            })
        );
        assert_eq!(
            check_chain_role([" MOCK:ok "], false),
            Err(MockError::MockOutsideTestRole {
                provider: " MOCK:ok ".to_owned()
            })
        );
        assert_eq!(check_chain_role(["mock:timeout", "mock:ok"], true), Ok(()));
        assert_eq!(
            check_chain_role(["openai:gpt-6-luna", "claude:haiku"], false),
            Ok(())
        );
        assert_eq!(check_chain_role(["mockx"], false), Ok(()));
    }

    #[tokio::test]
    async fn mock_errors_typed_zero_writes() {
        let clock = clock();
        let root = fixture_root();
        let before = snapshot(&root);
        let p = provider("mock", &clock, root.clone());
        let invalid = failure(AttemptOutcome::Invalid, 0);

        for case in ["missing", "not_json", "unknown_field", "ok_no_json"] {
            assert_eq!(
                p.call(&request("wa_intent", case), at(5_000)).await,
                invalid
            );
        }
        let mut bad_input = request("wa_intent", "ok");
        bad_input.input = "nope".to_owned();
        assert_eq!(p.call(&bad_input, at(5_000)).await, invalid);
        assert_eq!(
            p.call(&request("../wa_intent", "ok"), at(5_000)).await,
            invalid
        );

        let shared: Arc<dyn Clock> = Arc::new(clock.clone());
        assert!(MockProvider::new("mock:bogus", shared.clone(), root.clone()).is_err());
        assert!(MockProvider::new("mockx", shared, root.clone()).is_err());
        assert!(check_chain_role(["mock"], false).is_err());

        // A deadline already in the past times out, in both modes.
        clock.advance(Duration::from_millis(10));
        let past = at(5);
        let forced = provider("mock:ok", &clock, root.clone());
        assert_eq!(
            forced.call(&request("wa_intent", "ok"), past).await,
            failure(AttemptOutcome::Timeout, 0)
        );
        assert_eq!(
            p.call(&request("wa_intent", "ok"), past).await,
            failure(AttemptOutcome::Timeout, 0)
        );

        // Nothing carried over: the same provider still serves a reply.
        assert_eq!(
            p.call(&request("wa_intent", "ok"), at(5_000)).await,
            reply(r#"{"intent":"buy","qty":5}"#, 0)
        );
        assert_eq!(
            forced.call(&request("wa_intent", "ok"), at(5_000)).await,
            reply("{}", 0)
        );

        assert_eq!(snapshot(&root), before);
    }

    #[tokio::test]
    async fn mock_chain_bridge() {
        let clock = clock();
        let steps = chain_steps(Arc::new(clock.clone()) as Arc<dyn Clock>, fixture_root());
        let mut names: Vec<&str> = steps.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "mock",
                "mock:error",
                "mock:invalid",
                "mock:limit",
                "mock:ok",
                "mock:timeout"
            ]
        );
        assert!(steps.values().all(|s| s.kind() == ProviderKind::Cloud));

        let ok = |json: &str| {
            Ok::<_, CallFailure>(CallOk {
                json: json.to_owned(),
                model: MODEL.to_owned(),
            })
        };
        let deadline = at(5_000);
        let fixtures = [
            ("ok", ok(r#"{"intent":"buy","qty":5}"#)),
            ("timeout", Err(CallFailure::Timeout)),
            ("limit", Err(CallFailure::Limit)),
            ("error", Err(CallFailure::Error)),
            ("invalid", Err(CallFailure::Invalid)),
            ("missing", Err(CallFailure::Invalid)),
        ];
        for (case, want) in fixtures {
            let got = steps["mock"]
                .call(&request("wa_intent", case), deadline)
                .await;
            assert_eq!(got, want, "case {case}");
        }
        let forced = [
            ("mock:ok", ok("{}")),
            ("mock:timeout", Err(CallFailure::Timeout)),
            ("mock:limit", Err(CallFailure::Limit)),
            ("mock:error", Err(CallFailure::Error)),
            ("mock:invalid", Err(CallFailure::Invalid)),
        ];
        for (name, want) in forced {
            let got = steps[name]
                .call(&request("wa_intent", "ok"), deadline)
                .await;
            assert_eq!(got, want, "name {name}");
        }
    }

    #[tokio::test]
    async fn mock_chain_role_in_adapter() {
        let clock = clock();
        let shared: Arc<dyn Clock> = Arc::new(clock.clone());
        let mut req = request("wa_intent", "ok");
        req.chain = vec![ChainStep::new("mock", None)];
        req.cloud_window_ms = 5_000;

        let refused =
            ChainAdapter::new(shared.clone(), chain_steps(shared.clone(), fixture_root()));
        let err = refused.extract(req.clone()).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(
            err.detail,
            "provider \"mock\" is allowed only in the test role"
        );

        let test_role = ChainAdapter::new(shared.clone(), chain_steps(shared, fixture_root()))
            .with_test_role(true);
        let resp = test_role.extract(req).await.unwrap();
        assert_eq!(resp.status, ExtractStatus::Ok);
        assert_eq!(resp.provider.as_deref(), Some("mock"));
        assert_eq!(resp.model.as_deref(), Some("mock"));
        assert_eq!(resp.json.as_deref(), Some(r#"{"intent":"buy","qty":5}"#));
    }
}
