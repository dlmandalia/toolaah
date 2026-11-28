//! U1.76 (M29): the OpenAI provider step, model `gpt-6-luna`, driven through
//! a fake transport and a fake clock. Nothing here calls the network or waits
//! in real time.

mod support;

mod openai {
    use std::collections::BTreeSet;
    use std::future::Future;
    use std::sync::Arc;
    use std::task::Poll;
    use std::time::Duration;

    use serde_json::{Value, json};
    use toolaah_ai_adapter::openai::{
        ENDPOINT, MAX_REPLY_BYTES, MODEL, OpenAiConfig, OpenAiProvider, PROVIDER_ID, StepInput,
        StepOk, TransportError,
    };
    use toolaah_ports::{AttemptOutcome, Mono, UtcTime};

    use crate::support::{Canned, FAKE_KEY, FakeClock, FakeTransport, KeyFile};

    const SNAPSHOT_MODEL: &str = "gpt-6-luna-2026-11-01";
    const PROMPT: &str = "Read the WhatsApp message and fill the wa_intent schema.";
    const INPUT: &str = r#"{"text":"need 5 bags urea"}"#;
    const CTX: &str = r#"{"lang":"en","known_items":["urea"]}"#;
    const GOOD_TEXT: &str = r#"{"intent":"buy","qty":5}"#;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "intent": {"type": "string"},
                "qty": {"type": "integer"}
            },
            "required": ["intent", "qty"],
            "additionalProperties": false
        })
    }

    fn step_input() -> StepInput {
        StepInput {
            prompt: PROMPT.to_owned(),
            schema_name: "wa_intent".to_owned(),
            schema: schema(),
            input: INPUT.to_owned(),
            ctx: CTX.to_owned(),
        }
    }

    fn deadline() -> Mono {
        Mono::from_duration(Duration::from_secs(10))
    }

    fn fake_clock() -> FakeClock {
        FakeClock::new(UtcTime::from_unix_micros(1_795_000_000_000_000))
    }

    fn provider(
        transport: &Arc<FakeTransport>,
        clock: &FakeClock,
        key: &KeyFile,
    ) -> OpenAiProvider {
        OpenAiProvider::new(
            Arc::clone(transport) as _,
            Arc::new(clock.clone()),
            OpenAiConfig {
                key_file: key.path().to_path_buf(),
            },
        )
    }

    fn reply(status: &str, content: Value) -> Vec<u8> {
        let body = json!({
            "id": "resp_0001",
            "object": "response",
            "status": status,
            "model": SNAPSHOT_MODEL,
            "output": [
                {"type": "reasoning", "id": "rs_1", "summary": []},
                {"type": "message", "id": "msg_1", "role": "assistant", "content": content}
            ]
        });
        body.to_string().into_bytes()
    }

    fn completed(text: &str) -> Canned {
        Canned::Reply(
            200,
            reply(
                "completed",
                json!([{"type": "output_text", "text": text, "annotations": []}]),
            ),
        )
    }

    fn outcome(r: &Result<StepOk, AttemptOutcome>) -> AttemptOutcome {
        match r {
            Ok(_) => AttemptOutcome::Ok,
            Err(o) => *o,
        }
    }

    /// Polls the step once (so the transport is called), moves the clock past
    /// the deadline, then finishes the step.
    async fn call_past_deadline(
        p: &OpenAiProvider,
        clock: &FakeClock,
    ) -> Result<StepOk, AttemptOutcome> {
        let input = step_input();
        let mut fut = std::pin::pin!(p.call(&input, deadline()));
        let first =
            std::future::poll_fn(|cx| Poll::Ready(fut.as_mut().poll(cx).is_pending())).await;
        assert!(first, "step finished before the deadline");
        clock.advance(Duration::from_secs(11));
        fut.await
    }

    /// Every canned reply from acceptance criterion 5 and its outcome.
    fn table() -> Vec<(&'static str, Canned, AttemptOutcome)> {
        vec![
            ("completed success", completed(GOOD_TEXT), AttemptOutcome::Ok),
            (
                "429",
                Canned::Reply(
                    429,
                    br#"{"error":{"message":"slow down","type":"requests","code":"rate_limit_exceeded"}}"#
                        .to_vec(),
                ),
                AttemptOutcome::Limit,
            ),
            (
                "400 insufficient_quota",
                Canned::Reply(
                    400,
                    br#"{"error":{"message":"quota","type":"insufficient_quota","code":"insufficient_quota"}}"#
                        .to_vec(),
                ),
                AttemptOutcome::Limit,
            ),
            (
                "500",
                Canned::Reply(500, br#"{"error":{"message":"boom","type":"server_error"}}"#.to_vec()),
                AttemptOutcome::Error,
            ),
            (
                "401",
                Canned::Reply(
                    401,
                    br#"{"error":{"message":"bad key","type":"invalid_request_error","code":"invalid_api_key"}}"#
                        .to_vec(),
                ),
                AttemptOutcome::Error,
            ),
            (
                "transport connect error",
                Canned::Fail(TransportError::Connect),
                AttemptOutcome::Error,
            ),
            (
                "transport io error",
                Canned::Fail(TransportError::Io),
                AttemptOutcome::Error,
            ),
            (
                "transport reply over cap",
                Canned::Fail(TransportError::TooLarge),
                AttemptOutcome::Error,
            ),
            (
                "2xx non-JSON body",
                Canned::Reply(200, b"<html>gateway</html>".to_vec()),
                AttemptOutcome::Error,
            ),
            (
                "body of 256 KiB + 1 bytes",
                Canned::Reply(200, vec![b' '; MAX_REPLY_BYTES + 1]),
                AttemptOutcome::Error,
            ),
            (
                "refusal",
                Canned::Reply(
                    200,
                    reply(
                        "completed",
                        json!([{"type": "refusal", "refusal": "I can't help with that."}]),
                    ),
                ),
                AttemptOutcome::Invalid,
            ),
            (
                "incomplete",
                Canned::Reply(
                    200,
                    reply(
                        "incomplete",
                        json!([{"type": "output_text", "text": "{\"intent\":\"bu", "annotations": []}]),
                    ),
                ),
                AttemptOutcome::Invalid,
            ),
            ("output_text is a JSON array", completed("[1,2]"), AttemptOutcome::Invalid),
            ("output_text is plain text", completed("buy 5 bags"), AttemptOutcome::Invalid),
            (
                "object missing a required key",
                completed(r#"{"intent":"buy"}"#),
                AttemptOutcome::Invalid,
            ),
        ]
    }

    #[tokio::test]
    async fn at_fr_13_a() {
        assert_eq!(PROVIDER_ID, "openai:gpt-6-luna");
        assert_eq!(MODEL, "gpt-6-luna");
        let key = KeyFile::new(FAKE_KEY);
        let clock = fake_clock();
        let transport = FakeTransport::new(completed(GOOD_TEXT));
        let p = provider(&transport, &clock, &key);

        let result = p.call(&step_input(), deadline()).await;

        let ok = match result {
            Ok(ok) => ok,
            Err(o) => panic!("expected success, got {o:?}"),
        };
        assert_eq!(ok.json, GOOD_TEXT);
        assert_eq!(ok.model, "gpt-6-luna");
        assert_ne!(ok.model, SNAPSHOT_MODEL);

        assert_eq!(transport.calls(), 1);
        let sent = transport.sent();
        assert_eq!(sent.len(), 1);
        let req = &sent[0];
        assert_eq!(ENDPOINT, "https://api.openai.com/v1/responses");
        assert_eq!(req.url, "https://api.openai.com/v1/responses");
        assert_eq!(req.max_reply_bytes, 256 * 1024);
        assert!(
            req.headers
                .iter()
                .any(|(n, v)| n.eq_ignore_ascii_case("content-type") && v == "application/json")
        );
        let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
        assert_eq!(body["model"], "gpt-6-luna");
        assert_eq!(body["text"]["format"]["type"], "json_schema");
        assert_eq!(body["text"]["format"]["strict"], true);
        assert_eq!(body["text"]["format"]["name"], "wa_intent");
        assert_eq!(body["text"]["format"]["schema"], schema());
        assert_eq!(body["temperature"], 0);
        assert_eq!(body["store"], false);
    }

    #[tokio::test]
    async fn at_nfr_6_a() {
        let key = KeyFile::new(&format!("{FAKE_KEY}\n"));
        let clock = fake_clock();
        let transport = FakeTransport::new(completed(GOOD_TEXT));
        let p = provider(&transport, &clock, &key);
        assert!(!format!("{p:?}").contains(FAKE_KEY));

        assert!(p.call(&step_input(), deadline()).await.is_ok());

        assert_eq!(transport.calls(), 1);
        let req = transport.sent()[0].clone();
        let auth: Vec<&String> = req
            .headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case("authorization"))
            .map(|(_, v)| v)
            .collect();
        assert_eq!(auth, vec!["Bearer sk-test-FAKE-0000"]);
        assert!(!format!("{req:?}").contains(FAKE_KEY));

        let raw = String::from_utf8_lossy(&req.body).into_owned();
        assert!(!raw.contains(FAKE_KEY));
        assert!(!raw.contains("sk-test"));
        let lower = raw.to_ascii_lowercase();
        for banned in ["claim", "attempt", "host", "site", "metadata", "\"user\":"] {
            assert!(!lower.contains(banned), "body contains {banned}");
        }

        let body: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        let keys: BTreeSet<&str> = body
            .as_object()
            .map(|o| o.keys().map(String::as_str).collect())
            .unwrap_or_default();
        assert_eq!(
            keys,
            BTreeSet::from(["model", "input", "text", "temperature", "store"])
        );
        let messages = body["input"].as_array().cloned().unwrap_or_default();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["role"], "system");
        assert_eq!(messages[0]["content"], PROMPT);
        assert_eq!(messages[1]["role"], "user");
        let user: Value = messages[1]["content"]
            .as_str()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or(Value::Null);
        assert_eq!(
            user["input"],
            serde_json::from_str::<Value>(INPUT).unwrap_or(Value::Null)
        );
        assert_eq!(
            user["ctx"],
            serde_json::from_str::<Value>(CTX).unwrap_or(Value::Null)
        );
        assert_eq!(body["text"]["format"]["schema"], schema());

        // Failure results never carry the key either.
        for (_, canned, expected) in table().into_iter().skip(1) {
            let t = FakeTransport::new(canned);
            let r = provider(&t, &clock, &key)
                .call(&step_input(), deadline())
                .await;
            assert_eq!(outcome(&r), expected);
            assert!(!format!("{r:?}").contains(FAKE_KEY));
            assert!(!format!("{:?}", t.sent()).contains(FAKE_KEY));
        }

        // No key file: `Error`, and the transport is never called.
        key.delete();
        let t = FakeTransport::new(completed(GOOD_TEXT));
        let r = provider(&t, &clock, &key)
            .call(&step_input(), deadline())
            .await;
        assert_eq!(r.as_ref().err(), Some(&AttemptOutcome::Error));
        assert!(!format!("{r:?}").contains(FAKE_KEY));
        assert_eq!(t.calls(), 0);
    }

    #[tokio::test]
    async fn openai_implements_port_against_mock() {
        // The U1.74 chain trait is not on main yet (evidence/U1.76/defects.md
        // (b)), so the step is driven directly.
        let key = KeyFile::new(FAKE_KEY);
        let clock = fake_clock();
        for (name, canned, expected) in table() {
            let t = FakeTransport::new(canned);
            let r = provider(&t, &clock, &key)
                .call(&step_input(), deadline())
                .await;
            assert_eq!(outcome(&r), expected, "case {name}");
            assert_eq!(t.calls(), 1, "case {name}");
            assert_eq!(t.sent()[0].max_reply_bytes, MAX_REPLY_BYTES, "case {name}");
        }

        let t = FakeTransport::new(Canned::Never);
        let p = provider(&t, &clock, &key);
        let r = call_past_deadline(&p, &clock).await;
        assert_eq!(outcome(&r), AttemptOutcome::Timeout, "case never completes");
    }

    #[tokio::test]
    async fn openai_errors_typed_zero_writes() {
        let key = KeyFile::new(FAKE_KEY);
        let before = key.listing();
        assert_eq!(before, vec!["openai_key".to_owned()]);

        for (name, canned, expected) in table().into_iter().skip(1) {
            let clock = fake_clock();
            let t = FakeTransport::new(canned);
            let p = provider(&t, &clock, &key);
            let first = p.call(&step_input(), deadline()).await;
            let second = p.call(&step_input(), deadline()).await;
            assert_eq!(first.as_ref().err(), Some(&expected), "case {name}");
            assert_eq!(
                second.as_ref().err(),
                Some(&expected),
                "case {name}, second call"
            );
            assert_eq!(t.calls(), 2, "case {name}");
            assert_eq!(key.listing(), before, "case {name} wrote a file");
        }

        // Deadline wins: the transport future is dropped, on every call. Each
        // round gets a fresh clock so the deadline is still ahead at the start.
        let t = FakeTransport::new(Canned::Never);
        for round in 1..=2 {
            let clock = fake_clock();
            let p = provider(&t, &clock, &key);
            let r = call_past_deadline(&p, &clock).await;
            assert_eq!(r.as_ref().err(), Some(&AttemptOutcome::Timeout));
            assert_eq!(t.calls(), round);
            assert_eq!(t.dropped(), round);
        }

        // Deadline already passed: `Timeout` with no transport call.
        let clock = fake_clock();
        clock.advance(Duration::from_secs(20));
        let t = FakeTransport::new(completed(GOOD_TEXT));
        let p = provider(&t, &clock, &key);
        for _ in 0..2 {
            let r = p.call(&step_input(), deadline()).await;
            assert_eq!(r.as_ref().err(), Some(&AttemptOutcome::Timeout));
        }
        assert_eq!(t.calls(), 0);

        // Caller drops the step: the transport future goes with it.
        let clock = fake_clock();
        let t = FakeTransport::new(Canned::Never);
        let p = provider(&t, &clock, &key);
        {
            let input = step_input();
            let mut fut = std::pin::pin!(p.call(&input, deadline()));
            let pending =
                std::future::poll_fn(|cx| Poll::Ready(fut.as_mut().poll(cx).is_pending())).await;
            assert!(pending);
            assert_eq!(t.calls(), 1);
            assert_eq!(t.dropped(), 0);
        }
        assert_eq!(t.dropped(), 1);
        assert_eq!(key.listing(), before);
    }
}
