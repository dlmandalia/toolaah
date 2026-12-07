//! U1.78 local llama.cpp provider step: AT-FR-120-a and port tests (07-test-plan line 125).
//! CR-074: the selected address over the real transport, and fail-closed dialling.
//! CR-083: the lazily addressed step (`lazy.rs`).

mod fake_clock;
mod lazy;
mod stub;

mod local {
    use std::collections::{BTreeMap, VecDeque};
    use std::ffi::OsStr;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use serde_json::{Value, json};
    use toolaah_ai_adapter::local::{
        Failure, HttpReply, LocalConfig, LocalProvider, LocalRequest, LocalResult, LocalStep,
        MAX_BODY, PROVIDER, ProviderKind, Transport, TransportError, TransportFuture, select_addr,
    };
    use toolaah_ports::{AttemptOutcome, Clock, Mono};

    use crate::fake_clock::FakeClock;
    use crate::stub;

    const MODEL: &str = "test-model";
    const PROMPT: &str = "PROMPT_SECRET extract the trade";
    const CONTENT_SECRET: &str = "CONTENT_SECRET";

    fn cfg(addr: &str) -> LocalConfig {
        LocalConfig {
            addr: addr.to_string(),
            model: MODEL.to_string(),
        }
    }

    fn schema() -> Value {
        json!({"type": "object", "properties": {"a": {"type": "integer"}}, "title": "SCHEMA_SECRET"})
    }

    fn req(prompt: &str) -> LocalRequest {
        LocalRequest {
            prompt: prompt.to_string(),
            json_schema: schema(),
        }
    }

    fn real(addr: &str, clock: &FakeClock) -> LocalProvider {
        LocalProvider::new(cfg(addr), Arc::new(clock.clone()))
    }

    fn deadline(clock: &FakeClock, secs: u64) -> Mono {
        clock
            .monotonic()
            .checked_add(Duration::from_secs(secs))
            .expect("deadline")
    }

    fn reply(content: &str, stop_type: &str) -> Vec<u8> {
        json!({"content": content, "stop_type": stop_type, "model": "/models/server-reported.bin"})
            .to_string()
            .into_bytes()
    }

    fn failure(step: &LocalStep) -> Option<Failure> {
        match &step.result {
            LocalResult::Failed(f) => Some(*f),
            LocalResult::Ok { .. } => None,
        }
    }

    fn outcome(step: &LocalStep) -> AttemptOutcome {
        step.result.outcome()
    }

    /// Runs one step against a fresh stub replying `status` / `body`.
    async fn via_stub(status: u16, body: Vec<u8>) -> LocalStep {
        let s = stub::respond(status, body).await;
        let clock = FakeClock::new();
        real(&s.addr, &clock)
            .call(req(PROMPT), deadline(&clock, 12))
            .await
    }

    /// What the scripted transport returns for one call.
    #[derive(Clone)]
    enum Scripted {
        Http(u16, Vec<u8>),
        Fail(TransportError),
        Pending,
    }

    /// Transport fake: counts calls, records the address and body, plays a script.
    #[derive(Default)]
    struct FakeTransport {
        calls: AtomicUsize,
        seen: Mutex<Vec<(String, Vec<u8>)>>,
        script: Mutex<VecDeque<Scripted>>,
    }

    impl FakeTransport {
        fn with(script: Vec<Scripted>) -> Arc<FakeTransport> {
            Arc::new(FakeTransport {
                script: Mutex::new(script.into()),
                ..FakeTransport::default()
            })
        }
    }

    impl Transport for FakeTransport {
        fn post(&self, addr: &str, body: Vec<u8>) -> TransportFuture {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.seen
                .lock()
                .expect("seen")
                .push((addr.to_string(), body));
            let next = self.script.lock().expect("script").pop_front();
            match next {
                Some(Scripted::Http(status, body)) => {
                    Box::pin(std::future::ready(Ok(HttpReply { status, body })))
                }
                Some(Scripted::Fail(e)) => Box::pin(std::future::ready(Err(e))),
                Some(Scripted::Pending) | None => Box::pin(std::future::pending()),
            }
        }
    }

    fn faked(clock: &FakeClock, t: &Arc<FakeTransport>) -> LocalProvider {
        let transport: Arc<dyn Transport> = Arc::clone(t) as Arc<dyn Transport>;
        LocalProvider::with_transport(
            cfg("llama.internal:8080"),
            Arc::new(clock.clone()),
            transport,
        )
    }

    #[tokio::test]
    async fn at_fr_120_a() {
        // Timeout: the stub takes the request and never answers; the clock reaches the deadline.
        let (addr, mut events) = stub::hang().await;
        let clock = FakeClock::new();
        let provider = real(&addr, &clock);
        let call = tokio::spawn(provider.call(req(PROMPT), deadline(&clock, 5)));
        assert_eq!(events.recv().await, Some("request"));
        clock.advance(Duration::from_secs(5));
        let step = call.await.expect("join");
        assert_eq!(failure(&step), Some(Failure::Timeout));
        assert_eq!(outcome(&step), AttemptOutcome::Timeout);
        assert_eq!(step.ms, 5000);
        assert_eq!(
            events.recv().await,
            Some("closed"),
            "socket dropped at deadline"
        );

        // Limit: 503 and 429.
        for status in [503, 429] {
            let step = via_stub(status, b"{}".to_vec()).await;
            assert_eq!(failure(&step), Some(Failure::Limit), "status {status}");
        }

        // Error: refused connection, 500, body over 256 KiB.
        let clock = FakeClock::new();
        let step = real(&stub::refused().await, &clock)
            .call(req(PROMPT), deadline(&clock, 12))
            .await;
        assert_eq!(failure(&step), Some(Failure::Error));
        assert_eq!(
            failure(&via_stub(500, reply("{\"a\":1}", "eos")).await),
            Some(Failure::Error)
        );
        assert_eq!(MAX_BODY, 262_144);
        let big = reply(&format!("{{\"a\":\"{}\"}}", "x".repeat(MAX_BODY)), "eos");
        assert!(big.len() > MAX_BODY);
        assert_eq!(failure(&via_stub(200, big).await), Some(Failure::Error));
        assert_eq!(
            failure(&via_stub(200, b"<html>not llama</html>".to_vec()).await),
            Some(Failure::Error)
        );

        // Invalid: non-object content and output cut off at the token limit.
        for body in [
            reply("[1,2]", "eos"),
            reply("not json", "eos"),
            reply("", "eos"),
            reply("{\"a\":1}", "limit"),
            json!({"content": "{\"a\":1}", "stopped_limit": true})
                .to_string()
                .into_bytes(),
        ] {
            let text = String::from_utf8_lossy(&body).to_string();
            assert_eq!(
                failure(&via_stub(200, body).await),
                Some(Failure::Invalid),
                "{text}"
            );
        }

        // A deadline at or before now: Timeout without touching the transport.
        let clock = FakeClock::new();
        clock.advance(Duration::from_secs(10));
        let t = FakeTransport::with(vec![]);
        let provider = faked(&clock, &t);
        for past in [
            Mono::from_duration(Duration::from_secs(4)),
            clock.monotonic(),
        ] {
            let step = provider.call(req(PROMPT), past).await;
            assert_eq!(failure(&step), Some(Failure::Timeout));
            assert_eq!(step.ms, 0);
        }
        assert_eq!(t.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn local_implements_port_against_mock() {
        assert_eq!(PROVIDER, "local");

        let s = stub::respond(200, reply("{\"a\":1}", "eos")).await;
        let clock = FakeClock::new();
        let provider = real(&s.addr, &clock);
        assert_eq!(provider.kind(), ProviderKind::Local);
        let step = provider.call(req(PROMPT), deadline(&clock, 12)).await;
        match &step.result {
            LocalResult::Ok { json, model } => {
                assert_eq!(json, "{\"a\":1}");
                assert_eq!(model, MODEL);
            }
            other => panic!("expected Ok, got {other:?}"),
        }
        assert_eq!(outcome(&step), AttemptOutcome::Ok);
        assert_eq!(step.ms, 0);

        let seen = s.requests();
        assert_eq!(seen.len(), 1, "exactly one request");
        let plain = &seen[0];
        assert_eq!(plain.request_line, "POST /completion HTTP/1.1");
        let headers: BTreeMap<_, _> = plain.headers.iter().cloned().collect();
        assert_eq!(headers.get("host"), Some(&s.addr));
        assert_eq!(
            headers.get("content-type").map(String::as_str),
            Some("application/json")
        );
        assert_eq!(
            headers.get("content-length"),
            Some(&plain.body.len().to_string())
        );
        let body: Value = serde_json::from_slice(&plain.body).expect("json body");
        assert_eq!(body["n_predict"], json!(128));
        assert_eq!(body["temperature"].as_f64(), Some(0.0));
        assert_eq!(body["json_schema"], schema());
        assert_eq!(body["prompt"], json!(PROMPT));
        assert_eq!(body["cache_prompt"], json!(true));

        // Prompt text cannot reach the request line or headers.
        let evil = "a\r\nX-Evil: 1\r\n\r\nGET /../etc HTTP/1.1\r\n/../";
        let s2 = stub::respond(200, reply("{\"a\":1}", "eos")).await;
        let step = real(&s2.addr, &clock)
            .call(req(evil), deadline(&clock, 12))
            .await;
        assert_eq!(outcome(&step), AttemptOutcome::Ok);
        let seen2 = s2.requests();
        assert_eq!(seen2.len(), 1);
        let tricked = &seen2[0];
        assert_eq!(tricked.request_line, plain.request_line);
        let strip = |raw: &stub::Raw| -> BTreeMap<String, String> {
            raw.headers
                .iter()
                .filter(|(n, _)| n != "content-length" && n != "host")
                .cloned()
                .collect()
        };
        assert_eq!(strip(tricked), strip(plain));
        assert!(!tricked.headers.iter().any(|(n, _)| n == "x-evil"));
        let body: Value = serde_json::from_slice(&tricked.body).expect("json body");
        assert_eq!(body["prompt"], json!(evil));

        // The transport seam gets the configured address and the same body.
        let t = FakeTransport::with(vec![Scripted::Http(200, reply("{\"a\":1}", "eos"))]);
        let step = faked(&clock, &t)
            .call(req(PROMPT), deadline(&clock, 12))
            .await;
        assert_eq!(outcome(&step), AttemptOutcome::Ok);
        let seen = t.seen.lock().expect("seen").clone();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].0, "llama.internal:8080");
        let sent: Value = serde_json::from_slice(&seen[0].1).expect("json body");
        assert_eq!(sent["prompt"], json!(PROMPT));
    }

    #[tokio::test]
    async fn local_errors_typed_zero_writes() {
        let ok = Scripted::Http(200, reply("{\"a\":1}", "eos"));
        let cases: Vec<(Scripted, Failure)> = vec![
            (Scripted::Fail(TransportError::Io), Failure::Error),
            (Scripted::Fail(TransportError::TooLarge), Failure::Error),
            (
                Scripted::Http(500, reply("{\"a\":1}", "eos")),
                Failure::Error,
            ),
            (
                Scripted::Http(404, b"CONTENT_SECRET".to_vec()),
                Failure::Error,
            ),
            (
                Scripted::Http(200, b"CONTENT_SECRET".to_vec()),
                Failure::Error,
            ),
            (
                Scripted::Http(200, vec![b' '; MAX_BODY + 1]),
                Failure::Error,
            ),
            (Scripted::Http(503, b"{}".to_vec()), Failure::Limit),
            (Scripted::Http(429, b"{}".to_vec()), Failure::Limit),
            (
                Scripted::Http(200, reply(&format!("[\"{CONTENT_SECRET}\"]"), "eos")),
                Failure::Invalid,
            ),
            (
                Scripted::Http(200, reply(&format!("not json {CONTENT_SECRET}"), "eos")),
                Failure::Invalid,
            ),
            (
                Scripted::Http(200, reply(&format!("{{\"{CONTENT_SECRET}\":1}}"), "limit")),
                Failure::Invalid,
            ),
            (Scripted::Pending, Failure::Timeout),
        ];

        for (case, want) in cases {
            let clock = FakeClock::new();
            let t = FakeTransport::with(vec![case.clone(), case, ok.clone()]);
            let provider = faked(&clock, &t);
            let mut got = Vec::new();
            for _ in 0..2 {
                let fut = provider.call(req(PROMPT), deadline(&clock, 3));
                if want == Failure::Timeout {
                    clock.advance(Duration::from_secs(3));
                }
                let step = fut.await;
                let text = format!("{step:?} {:?}", step.result);
                assert!(!text.contains("PROMPT_SECRET"), "{text}");
                assert!(!text.contains(CONTENT_SECRET), "{text}");
                assert!(!text.contains("SCHEMA_SECRET"), "{text}");
                assert_eq!(failure(&step), Some(want), "{text}");
                got.push(failure(&step));
            }
            assert_eq!(got[0], got[1], "same input, same outcome");
            let after = provider.call(req(PROMPT), deadline(&clock, 3)).await;
            assert_eq!(outcome(&after), AttemptOutcome::Ok, "usable after {want:?}");
            assert_eq!(t.calls.load(Ordering::SeqCst), 3);
        }

        // Each failure kind maps onto the shared contract outcome.
        assert_eq!(Failure::Timeout.outcome(), AttemptOutcome::Timeout);
        assert_eq!(Failure::Limit.outcome(), AttemptOutcome::Limit);
        assert_eq!(Failure::Error.outcome(), AttemptOutcome::Error);
        assert_eq!(Failure::Invalid.outcome(), AttemptOutcome::Invalid);

        // Request Debug carries neither prompt nor schema.
        let text = format!("{:?}", req(PROMPT));
        assert!(
            !text.contains("PROMPT_SECRET") && !text.contains("SCHEMA_SECRET"),
            "{text}"
        );
    }

    /// CR-074: the selector's address for override `addr`.
    fn selected(addr: &str) -> String {
        select_addr(Some(OsStr::new(addr)), || panic!("resolver consulted")).expect("allowed")
    }

    #[tokio::test]
    async fn selected_loopback_addr_reaches_fake_llama() {
        let s = stub::respond(200, reply("{\"a\":1}", "eos")).await;
        let addr = selected(&s.addr);
        assert_eq!(addr, s.addr);
        let clock = FakeClock::new();
        let step = real(&addr, &clock)
            .call(req(PROMPT), deadline(&clock, 12))
            .await;
        assert_eq!(outcome(&step), AttemptOutcome::Ok);
        let seen = s.requests();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].request_line, "POST /completion HTTP/1.1");
    }

    #[tokio::test]
    async fn missing_listener_fails_closed_without_other_dial() {
        let (other, accepted) = stub::counting().await;
        let addr = selected(&stub::refused().await);
        let clock = FakeClock::new();
        let step = real(&addr, &clock)
            .call(req(PROMPT), deadline(&clock, 12))
            .await;
        assert_eq!(failure(&step), Some(Failure::Error));
        assert_eq!(outcome(&step), AttemptOutcome::Error);
        // The other listener is still up and reachable, yet saw nothing.
        assert_eq!(accepted.load(Ordering::SeqCst), 0, "dialled {other}");
    }
}
