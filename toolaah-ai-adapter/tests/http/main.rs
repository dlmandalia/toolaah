//! U1.73 (M29): `POST /v1/extract` handler (contracts/openapi/paths/extract.yaml;
//! 04-lld/00-error-codes §1, §2). Each test serves the real `router` on a loopback
//! port and drives it with raw HTTP/1.1 against a fake `AiAdapter` port.
#![forbid(unsafe_code)]

mod support;

mod http_extract {
    use std::collections::BTreeSet;

    use serde_json::{Value, json};
    use toolaah_ports::{
        AttemptOutcome, ChainStep, Error, ErrorCode, ExtractAttempt, ExtractResponse,
        ExtractStatus, FieldErr,
    };
    use toolaah_types::AskId;

    use crate::support::{FakePort, post};

    const PROBLEM: &str = "application/problem+json";
    const FIELDS: [&str; 10] = [
        "job",
        "prompt_ver",
        "schema_ver",
        "input",
        "ctx",
        "chain",
        "claim_key",
        "attempt_id",
        "cloud_window_ms",
        "local_deadline_ms",
    ];

    fn valid_body() -> Value {
        json!({
            "job": "wa_intent",
            "prompt_ver": "v1",
            "schema_ver": "v2",
            "input": {"text": "buy 1 kg", "n": 2},
            "ctx": {"party": "p1", "tags": ["a", "b"]},
            "chain": [
                {"provider": "alpha", "cap_ms": 3000},
                {"provider": "beta", "cap_ms": null}
            ],
            "claim_key": "msg-77",
            "attempt_id": 3,
            "cloud_window_ms": 5450,
            "local_deadline_ms": 12000,
            "unknown_extra": true
        })
    }

    fn ok_response() -> ExtractResponse {
        let mut resp = ExtractResponse::new(ExtractStatus::Ok, 812, 40);
        resp.json = Some(r#"{"kind":"booking","qty":1}"#.to_owned());
        resp.provider = Some("beta".to_owned());
        resp.model = Some("model-x".to_owned());
        resp.attempts = vec![
            ExtractAttempt::new("alpha", AttemptOutcome::Timeout, 3000),
            ExtractAttempt::new("alpha", AttemptOutcome::Limit, 5),
            ExtractAttempt::new("alpha", AttemptOutcome::Error, 6),
            ExtractAttempt::new("alpha", AttemptOutcome::Invalid, 7),
            ExtractAttempt::new("beta", AttemptOutcome::Ok, 800),
        ];
        resp
    }

    fn exhausted_response() -> ExtractResponse {
        let mut resp = ExtractResponse::new(ExtractStatus::Exhausted, 5400, 0);
        resp.attempts = vec![
            ExtractAttempt::new("alpha", AttemptOutcome::Skipped, 0),
            ExtractAttempt::new("beta", AttemptOutcome::Busy, 1),
            ExtractAttempt::new("gamma", AttemptOutcome::Fenced, 2),
        ];
        resp
    }

    fn bytes(v: &Value) -> Vec<u8> {
        serde_json::to_vec(v).expect("encode")
    }

    fn keys(v: &Value) -> BTreeSet<String> {
        v.as_object()
            .expect("object body")
            .keys()
            .cloned()
            .collect()
    }

    fn assert_problem(body: &Value, status: u16, code: &str, code_num: u64) {
        for key in ["type", "title", "status", "code", "code_num", "trace_id"] {
            assert!(body.get(key).is_some(), "problem lacks {key}: {body}");
        }
        assert_eq!(body["type"], format!("urn:toolaah:err:{code}"), "{body}");
        assert_eq!(body["status"], status, "{body}");
        assert_eq!(body["code"], code, "{body}");
        assert_eq!(body["code_num"], code_num, "{body}");
        assert!(body["trace_id"].is_string(), "{body}");
        assert!(body["title"].is_string(), "{body}");
    }

    #[tokio::test]
    async fn at_fr_13_a() {
        let orders: [&[(&str, Option<u32>)]; 2] = [
            &[("a", Some(3000)), ("b", Some(1500)), ("c", None)],
            &[("c", Some(2000)), ("a", Some(1000)), ("b", None)],
        ];
        for order in orders {
            let port = FakePort::new(Ok(ok_response()));
            let mut body = valid_body();
            body["chain"] = order
                .iter()
                .map(|(p, cap)| json!({"provider": p, "cap_ms": cap}))
                .collect();
            let reply = post(port.clone(), &bytes(&body)).await;
            assert_eq!(reply.status, 200, "{}", reply.body);

            let calls = port.calls();
            assert_eq!(calls.len(), 1);
            let want: Vec<ChainStep> = order
                .iter()
                .map(|(p, cap)| ChainStep::new(*p, *cap))
                .collect();
            assert_eq!(calls[0].chain, want, "chain must reach the port as sent");
        }
    }

    #[tokio::test]
    async fn http_implements_port_against_mock() {
        // ok: every request field reaches the port; the 200 body has all seven keys.
        let port = FakePort::new(Ok(ok_response()));
        let sent = valid_body();
        let reply = post(port.clone(), &bytes(&sent)).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert!(reply.content_type.starts_with("application/json"));

        let calls = port.calls();
        assert_eq!(calls.len(), 1);
        let req = &calls[0];
        assert_eq!(req.job, "wa_intent");
        assert_eq!(req.prompt_ver, "v1");
        assert_eq!(req.schema_ver, "v2");
        assert_eq!(req.claim_key, "msg-77");
        assert_eq!(req.attempt_id, 3);
        assert_eq!(req.cloud_window_ms, 5450);
        assert_eq!(req.local_deadline_ms, 12000);
        assert_eq!(
            req.chain,
            vec![
                ChainStep::new("alpha", Some(3000)),
                ChainStep::new("beta", None)
            ]
        );
        assert_eq!(
            serde_json::from_str::<Value>(&req.input).expect("input"),
            sent["input"]
        );
        assert_eq!(
            serde_json::from_str::<Value>(&req.ctx).expect("ctx"),
            sent["ctx"]
        );
        assert_eq!(
            req.input, r#"{"n":2,"text":"buy 1 kg"}"#,
            "compact JSON text"
        );

        let seven: BTreeSet<String> = [
            "status",
            "json",
            "provider",
            "model",
            "latency_ms",
            "queue_ms",
            "attempts",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let body = &reply.body;
        assert_eq!(keys(body), seven);
        assert_eq!(body["status"], "ok");
        assert_eq!(body["json"], json!({"kind": "booking", "qty": 1}));
        assert_eq!(body["provider"], "beta");
        assert_eq!(body["model"], "model-x");
        assert_eq!(body["latency_ms"], 812);
        assert_eq!(body["queue_ms"], 40);
        let mut outcomes = Vec::new();
        for a in body["attempts"].as_array().expect("attempts") {
            assert_eq!(
                keys(a),
                ["ms", "outcome", "provider"].map(String::from).into()
            );
            outcomes.push(a["outcome"].as_str().expect("outcome").to_owned());
        }
        assert_eq!(
            body["attempts"][0],
            json!({"provider": "alpha", "outcome": "timeout", "ms": 3000})
        );

        // exhausted is a 200 with nulls, not an error.
        let port = FakePort::new(Ok(exhausted_response()));
        let reply = post(port.clone(), &bytes(&valid_body())).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(port.calls().len(), 1);
        let body = &reply.body;
        assert_eq!(keys(body), seven);
        assert_eq!(body["status"], "exhausted");
        assert_eq!(body["json"], Value::Null);
        assert_eq!(body["provider"], Value::Null);
        assert_eq!(body["model"], Value::Null);
        assert_eq!(body["latency_ms"], 5400);
        assert_eq!(body["queue_ms"], 0);
        for a in body["attempts"].as_array().expect("attempts") {
            outcomes.push(a["outcome"].as_str().expect("outcome").to_owned());
        }

        // All eight outcome names, spelled as in extract.yaml.
        assert_eq!(
            outcomes,
            [
                "timeout", "limit", "error", "invalid", "ok", "skipped", "busy", "fenced"
            ]
        );

        // json that is not an object gives 500 INTERNAL, never a malformed 200.
        for bad in ["not json", "[1,2]", "7"] {
            let mut resp = ok_response();
            resp.json = Some(bad.to_owned());
            let port = FakePort::new(Ok(resp));
            let reply = post(port.clone(), &bytes(&valid_body())).await;
            assert_eq!(reply.status, 500, "{bad}: {}", reply.body);
            assert!(reply.content_type.starts_with(PROBLEM));
            assert_problem(&reply.body, 500, "INTERNAL", 9001);
            assert_eq!(port.calls().len(), 1);
        }
    }

    fn with(f: impl FnOnce(&mut Value)) -> Vec<u8> {
        let mut body = valid_body();
        f(&mut body);
        bytes(&body)
    }

    #[tokio::test]
    async fn http_errors_typed_zero_writes() {
        // (body, failing path, rule) -> 422 VALIDATION, zero port calls.
        let mut cases: Vec<(String, Vec<u8>, &str, &str)> = vec![
            ("not json".into(), b"{\"job\": ".to_vec(), "body", "json"),
            ("not an object".into(), b"[1, 2]".to_vec(), "body", "type"),
        ];
        for field in FIELDS {
            cases.push((
                format!("missing {field}"),
                with(|b| {
                    b.as_object_mut().expect("obj").remove(field);
                }),
                field,
                "required",
            ));
            cases.push((
                format!("null {field}"),
                with(|b| b[field] = Value::Null),
                field,
                "required",
            ));
        }
        for field in ["job", "prompt_ver", "schema_ver", "claim_key"] {
            cases.push((
                format!("{field} not string"),
                with(|b| b[field] = json!(12)),
                field,
                "type",
            ));
        }
        let typed: Vec<(&str, Value, &str, &str)> = vec![
            ("input", json!("text"), "input", "type"),
            ("ctx", json!([1]), "ctx", "type"),
            ("chain", json!({"provider": "a"}), "chain", "type"),
            ("chain", json!([]), "chain", "minItems"),
            (
                "chain",
                json!([
                    {"provider": "a", "cap_ms": 1}, {"provider": "b", "cap_ms": 1},
                    {"provider": "c", "cap_ms": 1}, {"provider": "d", "cap_ms": 1},
                    {"provider": "e", "cap_ms": null}
                ]),
                "chain",
                "maxItems",
            ),
            ("chain", json!(["alpha"]), "chain[0]", "type"),
            (
                "chain",
                json!([{"cap_ms": null}]),
                "chain[0].provider",
                "required",
            ),
            (
                "chain",
                json!([{"provider": 5, "cap_ms": null}]),
                "chain[0].provider",
                "type",
            ),
            (
                "chain",
                json!([{"provider": "a", "cap_ms": 10}, {"provider": "", "cap_ms": null}]),
                "chain[1].provider",
                "minLength",
            ),
            (
                "chain",
                json!([{"provider": "a"}]),
                "chain[0].cap_ms",
                "required",
            ),
            (
                "chain",
                json!([{"provider": "a", "cap_ms": 0}]),
                "chain[0].cap_ms",
                "minimum",
            ),
            (
                "chain",
                json!([{"provider": "a", "cap_ms": -5}]),
                "chain[0].cap_ms",
                "minimum",
            ),
            (
                "chain",
                json!([{"provider": "a", "cap_ms": 4_294_967_296_u64}]),
                "chain[0].cap_ms",
                "maximum",
            ),
            (
                "chain",
                json!([{"provider": "a", "cap_ms": 1.5}]),
                "chain[0].cap_ms",
                "type",
            ),
            (
                "chain",
                json!([{"provider": "a", "cap_ms": "9"}]),
                "chain[0].cap_ms",
                "type",
            ),
            ("attempt_id", json!(0), "attempt_id", "minimum"),
            ("attempt_id", json!(-1), "attempt_id", "minimum"),
            (
                "attempt_id",
                json!(2_147_483_648_u64),
                "attempt_id",
                "maximum",
            ),
            ("attempt_id", json!("1"), "attempt_id", "type"),
            ("cloud_window_ms", json!(-1), "cloud_window_ms", "minimum"),
            (
                "cloud_window_ms",
                json!(4_294_967_296_u64),
                "cloud_window_ms",
                "maximum",
            ),
            ("cloud_window_ms", json!(2.5), "cloud_window_ms", "type"),
            (
                "local_deadline_ms",
                json!(-1),
                "local_deadline_ms",
                "minimum",
            ),
            (
                "local_deadline_ms",
                json!(u64::MAX),
                "local_deadline_ms",
                "maximum",
            ),
        ];
        for (field, value, path, rule) in typed {
            cases.push((
                format!("{field}={value}"),
                with(|b| b[field] = value.clone()),
                path,
                rule,
            ));
        }

        for (name, body, path, rule) in cases {
            let port = FakePort::new(Ok(ok_response()));
            let reply = post(port.clone(), &body).await;
            assert_eq!(reply.status, 422, "{name}: {}", reply.body);
            assert!(
                reply.content_type.starts_with(PROBLEM),
                "{name}: {}",
                reply.content_type
            );
            assert_problem(&reply.body, 422, "VALIDATION", 1001);
            let fields = reply.body["fields"].as_array().expect("fields[]");
            assert!(
                fields.contains(&json!({"path": path, "rule": rule})),
                "{name}: want {path}/{rule} in {}",
                reply.body
            );
            assert_eq!(port.calls().len(), 0, "{name}: port must not be called");
        }

        // Over 512 KB: 413 PAYLOAD_TOO_LARGE, zero port calls.
        let port = FakePort::new(Ok(ok_response()));
        let big = with(|b| b["input"] = json!({"text": "x".repeat(524_288)}));
        assert!(big.len() > 524_288);
        let reply = post(port.clone(), &big).await;
        assert_eq!(reply.status, 413, "{}", reply.body);
        assert!(reply.content_type.starts_with(PROBLEM));
        assert_problem(&reply.body, 413, "PAYLOAD_TOO_LARGE", 1004);
        assert_eq!(port.calls().len(), 0);

        // A body of exactly 512 KB is still accepted.
        let port = FakePort::new(Ok(ok_response()));
        let mut at_cap = with(|b| b["input"] = json!({"text": ""}));
        let pad = 524_288 - at_cap.len();
        at_cap = with(|b| b["input"] = json!({"text": "x".repeat(pad)}));
        assert_eq!(at_cap.len(), 524_288);
        let reply = post(port.clone(), &at_cap).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(port.calls().len(), 1);

        // Port Err: exactly one call, problem body from the 00-error-codes §2 table.
        let mut validation = Error::new(ErrorCode::Validation, "bad input");
        validation
            .fields
            .push(FieldErr::new("input.qty", "minimum"));
        let mut ambiguous = Error::new(ErrorCode::Ambiguous, "two readings");
        ambiguous.ask_id = Some(AskId::new(42));
        let port_errs: Vec<(Error, u16, &str, u64)> = vec![
            (validation, 422, "VALIDATION", 1001),
            (
                Error::new(ErrorCode::Busy, "permit full"),
                503,
                "BUSY",
                3004,
            ),
            (
                Error::new(ErrorCode::Internal, "bug"),
                500,
                "INTERNAL",
                9001,
            ),
            (
                Error::new(ErrorCode::AiExhausted, "chain ended"),
                500,
                "INTERNAL",
                9001,
            ),
            (ambiguous, 422, "AMBIGUOUS", 1002),
        ];
        for (err, status, code, code_num) in port_errs {
            let detail = err.detail.to_string();
            let port = FakePort::new(Err(err));
            let reply = post(port.clone(), &bytes(&valid_body())).await;
            assert_eq!(reply.status, status, "{code}: {}", reply.body);
            assert!(reply.content_type.starts_with(PROBLEM), "{code}");
            assert_problem(&reply.body, status, code, code_num);
            assert_eq!(reply.body["detail"], detail.as_str());
            assert_eq!(port.calls().len(), 1, "{code}: exactly one port call");
            match code {
                "VALIDATION" => assert_eq!(
                    reply.body["fields"],
                    json!([{"path": "input.qty", "rule": "minimum"}])
                ),
                "AMBIGUOUS" => assert_eq!(reply.body["ask_id"], 42),
                _ => assert!(reply.body.get("ask_id").is_none(), "{code}"),
            }
        }
    }
}
