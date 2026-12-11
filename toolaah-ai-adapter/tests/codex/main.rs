//! CR-057 (M29): the `openai:gpt-6-luna` step as a Codex CLI subprocess on
//! the ChatGPT subscription, driven against a fake `codex` executable (a
//! `sh` script, see `support`). Only the ignored `live` test starts the
//! real CLI; no other test reaches OpenAI or ChatGPT.
#![cfg(unix)]

mod live;
mod support;

mod codex {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use serde_json::{Value, json};
    use toolaah_ai_adapter::chain::{
        ChainAdapter, ChainProvider, FilePrompts, PromptSource, ProviderKind,
    };
    use toolaah_ai_adapter::codex::{
        self, CodexChainStep, CodexProvider, Failure, MAX_STDOUT_BYTES, NOT_SIGNED_IN, Reply,
    };
    use toolaah_clock::{Clock, FakeClock, Mono, SystemClock, UtcTime};
    use toolaah_ports::{
        AiAdapter, AttemptOutcome, ChainStep, ExtractRequest, ExtractResponse, ExtractStatus,
    };

    use crate::support::{
        Fake, FakeCli, Turn, agent_message, error_notification, gone, item, turn_completed,
    };

    const PROMPT: &str = "Read the leftover text and fill the wa_intent schema: need 5 bags urea";
    const GOOD: &str = r#"{"intent":"buy","qty":5}"#;
    /// A job C answer that has the schema's top-level `required` keys.
    const ANSWER: &str =
        r#"{"allocations":[],"confidence":0.9,"delivery_date":null,"unsure_fields":[]}"#;
    const WAIT: Duration = Duration::from_secs(20);

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": { "intent": { "type": "string" }, "qty": { "type": "integer" } },
            "required": ["intent", "qty"],
            "additionalProperties": false
        })
    }

    fn fake_clock() -> Arc<dyn Clock> {
        Arc::new(FakeClock::new(UtcTime::from_unix_micros(0)))
    }

    fn far(clock: &Arc<dyn Clock>) -> Mono {
        after(clock, Duration::from_secs(60))
    }

    fn after(clock: &Arc<dyn Clock>, d: Duration) -> Mono {
        clock.monotonic().checked_add(d).expect("deadline")
    }

    fn provider(clock: &Arc<dyn Clock>, fake: &FakeCli) -> CodexProvider {
        CodexProvider::new(Arc::clone(clock), fake.program.clone())
    }

    async fn call(p: &CodexProvider, deadline: Mono) -> Result<Reply, Failure> {
        tokio::time::timeout(WAIT, p.call(PROMPT, &schema(), deadline))
            .await
            .expect("call ends")
    }

    fn expect_fail(r: Result<Reply, Failure>) -> Failure {
        match r {
            Ok(reply) => panic!("expected a failure, got {reply:?}"),
            Err(f) => f,
        }
    }

    #[tokio::test]
    async fn codex_reply_ok_and_helper_reused() {
        let clock = fake_clock();
        let fake = FakeCli::new(
            "ok",
            Fake::turn(Turn::reply(&format!("```json\n{GOOD}\n```"))),
        );
        let p = provider(&clock, &fake);
        assert_eq!(codex::PROVIDER_NAME, "openai:gpt-6-luna");
        for _ in 0..2 {
            let reply = call(&p, far(&clock)).await.expect("reply");
            assert_eq!(reply.json, GOOD);
            assert_eq!(reply.model, "gpt-6-luna");
        }
        assert_eq!(fake.starts().len(), 1, "one helper serves both calls");
        assert_eq!(p.idle(), 1);

        let threads = fake.threads();
        assert_eq!(threads.len(), 2);
        let params = &threads[0]["params"];
        assert_eq!(params["ephemeral"], true);
        assert_eq!(params["sandbox"], "read-only");
        assert_eq!(params["approvalPolicy"], "never");
        assert_eq!(params["model"], "gpt-6-luna");
        let turns = fake.turns();
        assert_eq!(turns.len(), 2);
        let params = &turns[0]["params"];
        assert_eq!(params["threadId"], "t1");
        assert_eq!(params["input"], json!([{ "type": "text", "text": PROMPT }]));
        assert_eq!(params["outputSchema"], schema());
    }

    #[tokio::test]
    async fn codex_reply_not_json_or_short_is_invalid() {
        for text in ["not json", r#"["a"]"#, r#"{"intent":"buy"}"#] {
            let clock = fake_clock();
            let fake = FakeCli::new("invalid", Fake::turn(Turn::reply(text)));
            let p = provider(&clock, &fake);
            let f = expect_fail(call(&p, far(&clock)).await);
            assert_eq!(f.outcome, AttemptOutcome::Invalid, "{text}");
            assert_eq!(p.idle(), 1, "a finished turn keeps its helper");
        }
    }

    #[tokio::test]
    async fn codex_turn_without_message_is_invalid() {
        let clock = fake_clock();
        let turn = Turn::lines(&[turn_completed("completed", Value::Null)]);
        let fake = FakeCli::new("nomsg", Fake::turn(turn));
        let p = provider(&clock, &fake);
        let f = expect_fail(call(&p, far(&clock)).await);
        assert_eq!(f.outcome, AttemptOutcome::Invalid);
    }

    #[tokio::test]
    async fn codex_protocol_line_not_json_kills_helper() {
        let clock = fake_clock();
        let fake = FakeCli::new("garbage", Fake::turn(Turn::shell("echo 'not json-rpc'")));
        let p = provider(&clock, &fake);
        let f = expect_fail(call(&p, far(&clock)).await);
        assert_eq!(f.outcome, AttemptOutcome::Error);
        assert_eq!(f.reason, "cli output is not json-rpc");
        assert_eq!(p.idle(), 0);
        assert!(gone(fake.starts()[0]), "helper outlived a bad line");
    }

    #[tokio::test]
    async fn codex_oversize_output_kills_helper() {
        let clock = fake_clock();
        let big = format!(
            "head -c {} /dev/zero | tr '\\0' a; echo",
            MAX_STDOUT_BYTES + 10
        );
        let fake = FakeCli::new("big", Fake::turn(Turn::shell(&big)));
        let p = provider(&clock, &fake);
        let f = expect_fail(call(&p, far(&clock)).await);
        assert_eq!(f.outcome, AttemptOutcome::Error);
        assert_eq!(f.reason, "cli output over cap");
        assert_eq!(p.idle(), 0);
        assert!(gone(fake.starts()[0]), "helper outlived oversize output");
    }

    #[tokio::test]
    async fn codex_limit_is_limit() {
        let usage = Turn::failed(json!({
            "message": "Usage cap reached for this plan.",
            "codexErrorInfo": "usageLimitExceeded"
        }));
        let marker = Turn::failed(json!({ "message": "Rate limit reached, try later" }));
        let retry = Turn::lines(&[error_notification(json!({
            "message": "Reconnecting... 1/5",
            "codexErrorInfo": { "responseStreamDisconnected": { "httpStatusCode": 429 } }
        }))]);
        for turn in [usage, marker, retry] {
            let clock = fake_clock();
            let fake = FakeCli::new("limit", Fake::turn(turn));
            let p = provider(&clock, &fake);
            let f = expect_fail(call(&p, far(&clock)).await);
            assert_eq!(f.outcome, AttemptOutcome::Limit);
            assert_eq!(f.reason, "cli reported a limit");
        }
    }

    #[tokio::test]
    async fn codex_failed_turn_is_error() {
        let clock = fake_clock();
        let fake = FakeCli::new(
            "failed",
            Fake::turn(Turn::failed(
                json!({ "message": "boom", "codexErrorInfo": "other" }),
            )),
        );
        let p = provider(&clock, &fake);
        let f = expect_fail(call(&p, far(&clock)).await);
        assert_eq!(f.outcome, AttemptOutcome::Error);
        assert_eq!(f.reason, "cli turn failed");
    }

    #[tokio::test]
    async fn codex_not_signed_in_fails_closed() {
        let clock = fake_clock();
        let fake = FakeCli::new(
            "nologin",
            Fake {
                cold_secs: 0.0,
                signed_in: false,
                turn: Turn::reply(GOOD),
            },
        );
        let p = provider(&clock, &fake);
        let warm = p.warm().await.expect_err("warm-up must fail closed");
        assert_eq!(warm.reason, NOT_SIGNED_IN);
        assert_eq!(p.idle(), 0);
        let f = expect_fail(call(&p, far(&clock)).await);
        assert_eq!(f.outcome, AttemptOutcome::Error);
        assert_eq!(f.reason, NOT_SIGNED_IN);
        assert!(fake.turns().is_empty(), "no prompt sent while signed out");
        for pid in fake.starts() {
            assert!(gone(pid), "signed-out helper {pid} left running");
        }
        // Each call checks again, so a later login is picked up.
        assert_eq!(fake.starts().len(), codex::POOL_SIZE + 1);
    }

    #[tokio::test]
    async fn codex_unauthorized_mid_turn_fails_closed() {
        for info in [
            json!("unauthorized"),
            json!({ "responseStreamDisconnected": { "httpStatusCode": 401 } }),
        ] {
            let clock = fake_clock();
            let turn = Turn::lines(&[error_notification(json!({
                "message": "Reconnecting... 2/5",
                "codexErrorInfo": info
            }))]);
            let fake = FakeCli::new("401", Fake::turn(turn));
            let p = provider(&clock, &fake);
            let f = expect_fail(call(&p, far(&clock)).await);
            assert_eq!(f.outcome, AttemptOutcome::Error);
            assert_eq!(f.reason, NOT_SIGNED_IN);
            assert_eq!(p.idle(), 0);
            assert!(gone(fake.starts()[0]));
        }
    }

    #[tokio::test]
    async fn codex_server_request_is_error() {
        let clock = fake_clock();
        let ask =
            json!({ "id": 99, "method": "item/commandExecution/requestApproval", "params": {} });
        let fake = FakeCli::new("ask", Fake::turn(Turn::lines(&[ask])));
        let p = provider(&clock, &fake);
        let f = expect_fail(call(&p, far(&clock)).await);
        assert_eq!(f.outcome, AttemptOutcome::Error);
        assert_eq!(f.reason, "cli asked for approval");
        assert_eq!(p.idle(), 0);
    }

    // ---------- tools off (round-2 security review) ----------

    #[tokio::test]
    async fn codex_thread_turns_every_tool_off() {
        let clock = fake_clock();
        let fake = FakeCli::new("toolsoff", Fake::turn(Turn::reply(GOOD)));
        let p = provider(&clock, &fake);
        call(&p, far(&clock)).await.expect("reply");
        let threads = fake.threads();
        let config = &threads[0]["params"]["config"];
        let features = [
            "shell_tool",
            "unified_exec",
            "code_mode",
            "code_mode_only",
            "multi_agent",
            "multi_agent_v2",
            "view_image",
            "image_generation",
            "apps",
            "plugins",
            "computer_use",
            "browser_use",
            "browser_use_external",
            "in_app_browser",
            "hooks",
            "goals",
            "memories",
            "sleep_tool",
            "skill_search",
            "tool_suggest",
            "request_permissions_tool",
            "default_mode_request_user_input",
        ];
        for feature in features {
            assert_eq!(config[format!("features.{feature}")], false, "{feature}");
        }
        assert_eq!(config["web_search"], "disabled");
        assert_eq!(config["mcp_servers"], json!({}));
        let keys = config.as_object().expect("config object").len();
        assert_eq!(keys, features.len() + 2, "nothing else is overridden");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn codex_tool_item_kills_tree() {
        let clock = fake_clock();
        // An accepted-looking reply first: a tool item still fails the call.
        let turn = Turn::lines_then_hang(&[
            agent_message(GOOD),
            item("item/started", "commandExecution", "t1"),
        ]);
        let fake = FakeCli::new("tool", Fake::turn(turn));
        let p = provider(&clock, &fake);
        let f = expect_fail(call(&p, far(&clock)).await);
        assert_eq!(f.outcome, AttemptOutcome::Error);
        assert_eq!(f.reason, codex::TOOL_USED);
        assert_eq!(p.idle(), 0);
        let grandchild = fake.grandchild().expect("grandchild");
        assert!(gone(fake.starts()[0]), "helper outlived a tool item");
        assert!(gone(grandchild), "grandchild outlived a tool item");
    }

    #[tokio::test]
    async fn codex_any_tool_item_is_error() {
        let kinds = [
            "fileChange",
            "mcpToolCall",
            "dynamicToolCall",
            "collabAgentToolCall",
            "webSearch",
            "imageView",
            "imageGeneration",
            "functionCallOutput",
            "someFutureItem",
        ];
        for (kind, method, thread) in kinds.iter().map(|k| (*k, "item/started", "t1")).chain([
            ("commandExecution", "item/completed", "t1"),
            ("commandExecution", "item/started", "sub-agent"),
        ]) {
            let clock = fake_clock();
            let turn = Turn::lines(&[agent_message(GOOD), item(method, kind, thread)]);
            let fake = FakeCli::new("tools", Fake::turn(turn));
            let p = provider(&clock, &fake);
            let f = expect_fail(call(&p, far(&clock)).await);
            assert_eq!(f.outcome, AttemptOutcome::Error, "{kind} {method} {thread}");
            assert_eq!(f.reason, codex::TOOL_USED, "{kind} {method} {thread}");
            assert_eq!(p.idle(), 0, "{kind}");
            assert!(gone(fake.starts()[0]), "helper outlived a {kind} item");
        }
    }

    #[tokio::test]
    async fn codex_text_items_are_allowed() {
        let clock = fake_clock();
        let turn = Turn::lines(&[
            item("item/started", "userMessage", "t1"),
            item("item/completed", "userMessage", "t1"),
            item("item/started", "reasoning", "t1"),
            item("item/completed", "reasoning", "t1"),
            item("item/started", "agentMessage", "t1"),
            agent_message(GOOD),
            turn_completed("completed", Value::Null),
        ]);
        let fake = FakeCli::new("text", Fake::turn(turn));
        let p = provider(&clock, &fake);
        let reply = call(&p, far(&clock)).await.expect("reply");
        assert_eq!(reply.json, GOOD);
        assert_eq!(p.idle(), 1);
    }

    #[tokio::test]
    async fn codex_spawn_failure_is_error() {
        let clock = fake_clock();
        let p = CodexProvider::new(
            Arc::clone(&clock),
            PathBuf::from("/nonexistent/toolaah/codex"),
        );
        let f = expect_fail(call(&p, far(&clock)).await);
        assert_eq!(f.outcome, AttemptOutcome::Error);
        assert_eq!(f.reason, "cli spawn failed");
    }

    #[tokio::test]
    async fn codex_deadline_passed_starts_nothing() {
        let clock = fake_clock();
        let fake = FakeCli::new("late", Fake::turn(Turn::reply(GOOD)));
        let p = provider(&clock, &fake);
        let f = expect_fail(call(&p, clock.monotonic()).await);
        assert_eq!(f.outcome, AttemptOutcome::Timeout);
        assert!(fake.starts().is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn codex_timeout_kills_tree() {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let fake = FakeCli::new("hang", Fake::turn(Turn::hang()));
        let p = provider(&clock, &fake);
        let f = expect_fail(call(&p, after(&clock, Duration::from_millis(1500))).await);
        assert_eq!(f.outcome, AttemptOutcome::Timeout);
        assert_eq!(f.reason, "deadline reached");
        assert!(f.ms >= 1500, "{f:?}");
        let helper = fake.starts()[0];
        let grandchild = fake.grandchild().expect("grandchild started");
        assert!(gone(helper), "helper outlived the deadline");
        assert!(gone(grandchild), "grandchild outlived the deadline");
        assert_eq!(p.idle(), 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn codex_dropped_call_kills_tree() {
        let clock = fake_clock();
        let fake = FakeCli::new("drop", Fake::turn(Turn::hang()));
        let p = provider(&clock, &fake);
        let task = {
            let p = p.clone();
            let deadline = far(&clock);
            tokio::spawn(async move { p.call(PROMPT, &schema(), deadline).await })
        };
        fake.wait_for("grandchild", |f| f.grandchild().is_some());
        task.abort();
        assert!(task.await.is_err(), "aborted");
        let helper = fake.starts()[0];
        let grandchild = fake.grandchild().expect("grandchild");
        assert!(gone(helper), "helper outlived the dropped call");
        assert!(gone(grandchild), "grandchild outlived the dropped call");
        assert_eq!(p.idle(), 0);
    }

    #[tokio::test]
    async fn codex_dropping_provider_kills_idle_helpers() {
        let clock = fake_clock();
        let fake = FakeCli::new("idle", Fake::turn(Turn::reply(GOOD)));
        let p = provider(&clock, &fake);
        p.warm().await.expect("warm");
        assert_eq!(p.idle(), codex::POOL_SIZE);
        let pids = fake.starts();
        assert_eq!(pids.len(), codex::POOL_SIZE);
        drop(p);
        for pid in pids {
            assert!(gone(pid), "idle helper {pid} outlived the provider");
        }
    }

    // ---------- the 3.0 s step-1 cap (ADR-015, 03-hld-wa-path) ----------

    const CAP_MS: u32 = 3_000;
    const WINDOW_MS: u32 = 5_450;

    fn prompts() -> Arc<dyn PromptSource> {
        Arc::new(FilePrompts::new(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../prompts"),
        ))
    }

    fn request(chain: &[&str], claim_key: &str, attempt_id: i32, window_ms: u32) -> ExtractRequest {
        let mut req = ExtractRequest::default();
        req.job = "allot_extract".to_owned();
        req.prompt_ver = "v1".to_owned();
        req.schema_ver = "v1".to_owned();
        req.input = r#"{"file":"a.xlsx","sheets":[]}"#.to_owned();
        req.ctx = "{}".to_owned();
        req.chain = chain
            .iter()
            .map(|p| ChainStep::new(*p, Some(CAP_MS)))
            .collect();
        req.claim_key = claim_key.to_owned();
        req.attempt_id = attempt_id;
        req.cloud_window_ms = window_ms;
        req.local_deadline_ms = 30_000;
        req
    }

    fn adapter(clock: &Arc<dyn Clock>, steps: Vec<(&str, CodexProvider)>) -> Arc<ChainAdapter> {
        let map: HashMap<String, Arc<dyn ChainProvider>> = steps
            .into_iter()
            .map(|(n, p)| {
                let step: Arc<dyn ChainProvider> = Arc::new(CodexChainStep::new(p, prompts()));
                (n.to_owned(), step)
            })
            .collect();
        Arc::new(ChainAdapter::new(Arc::clone(clock), map))
    }

    fn outcomes(resp: &ExtractResponse) -> Vec<(String, AttemptOutcome)> {
        resp.attempts
            .iter()
            .map(|a| (a.provider.clone(), a.outcome))
            .collect()
    }

    #[tokio::test]
    async fn codex_step_is_cloud() {
        let clock = fake_clock();
        let fake = FakeCli::new("kind", Fake::turn(Turn::reply(ANSWER)));
        let step = CodexChainStep::new(provider(&clock, &fake), prompts());
        assert_eq!(step.kind(), ProviderKind::Cloud);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn codex_cold_start_misses_cap_warm_helper_fits() {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let slow = Fake {
            cold_secs: 4.0,
            signed_in: true,
            turn: Turn::reply(ANSWER),
        };

        // Cold: a 4 s start cannot fit the 3.0 s cap.
        let cold = FakeCli::new("cold", slow);
        let chain = adapter(
            &clock,
            vec![(codex::PROVIDER_NAME, provider(&clock, &cold))],
        );
        let resp = chain
            .extract(request(&[codex::PROVIDER_NAME], "c:cold", 1, WINDOW_MS))
            .await
            .expect("200");
        assert_eq!(
            outcomes(&resp),
            vec![(codex::PROVIDER_NAME.to_owned(), AttemptOutcome::Timeout)]
        );
        let ms = resp.attempts[0].ms;
        assert!(
            (CAP_MS..WINDOW_MS).contains(&ms),
            "cold attempt took {ms} ms"
        );
        assert!(gone(cold.starts()[0]), "timed-out helper left running");

        // Warm: the start is paid before the window opens.
        let warm = FakeCli::new(
            "warm",
            Fake {
                cold_secs: 4.0,
                signed_in: true,
                turn: Turn::reply(ANSWER),
            },
        );
        let p = provider(&clock, &warm);
        let t0 = clock.monotonic();
        p.warm().await.expect("warm");
        let warm_ms = clock.monotonic().as_duration() - t0.as_duration();
        assert!(warm_ms >= Duration::from_secs(4), "{warm_ms:?}");
        let chain = adapter(&clock, vec![(codex::PROVIDER_NAME, p.clone())]);
        for key in ["c:warm:1", "c:warm:2"] {
            let resp = chain
                .extract(request(&[codex::PROVIDER_NAME], key, 1, WINDOW_MS))
                .await
                .expect("200");
            assert_eq!(resp.status, ExtractStatus::Ok);
            assert!(
                resp.attempts[0].ms < CAP_MS,
                "warm call took {} ms",
                resp.attempts[0].ms
            );
            assert_eq!(resp.json.as_deref(), Some(ANSWER));
        }
        assert_eq!(
            warm.starts().len(),
            codex::POOL_SIZE,
            "no start inside the window"
        );
    }

    // ---------- permits and the attempt fence (ADR-015 N1) ----------

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn codex_busy_when_cloud_pool_is_full() {
        let clock = fake_clock();
        let fake = FakeCli::new("busy", Fake::turn(Turn::hang()));
        let chain = adapter(
            &clock,
            vec![(codex::PROVIDER_NAME, provider(&clock, &fake))],
        );
        let mut held = Vec::new();
        for key in ["c:busy:1", "c:busy:2"] {
            let chain = Arc::clone(&chain);
            let req = request(&[codex::PROVIDER_NAME], key, 1, 30_000);
            held.push(tokio::spawn(async move { chain.extract(req).await }));
        }
        fake.wait_for("two turns", |f| f.turns().len() == 2);
        let resp = chain
            .extract(request(&[codex::PROVIDER_NAME], "c:busy:3", 1, 1_000))
            .await
            .expect("200");
        assert_eq!(
            outcomes(&resp),
            vec![(codex::PROVIDER_NAME.to_owned(), AttemptOutcome::Busy)]
        );
        assert_eq!(fake.starts().len(), 2, "a busy step starts no helper");
        for h in held {
            h.abort();
        }
    }

    #[tokio::test]
    async fn codex_fenced_lower_attempt_id_starts_no_helper() {
        let clock = fake_clock();
        let fake = FakeCli::new("fence", Fake::turn(Turn::reply(ANSWER)));
        let chain = adapter(
            &clock,
            vec![(codex::PROVIDER_NAME, provider(&clock, &fake))],
        );
        let newer = chain
            .extract(request(&[codex::PROVIDER_NAME], "c:fence", 2, 30_000))
            .await
            .expect("200");
        assert_eq!(newer.status, ExtractStatus::Ok);
        let older = chain
            .extract(request(&[codex::PROVIDER_NAME], "c:fence", 1, 30_000))
            .await
            .expect("200");
        assert_eq!(older.status, ExtractStatus::Exhausted);
        assert_eq!(
            outcomes(&older),
            vec![(codex::PROVIDER_NAME.to_owned(), AttemptOutcome::Fenced)]
        );
        assert_eq!(fake.turns().len(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn codex_fenced_mid_call_kills_tree() {
        const OTHER: &str = "codex-other";
        let clock = fake_clock();
        let hang = FakeCli::new("super-hang", Fake::turn(Turn::hang()));
        let ok = FakeCli::new("super-ok", Fake::turn(Turn::reply(ANSWER)));
        let chain = adapter(
            &clock,
            vec![
                (codex::PROVIDER_NAME, provider(&clock, &hang)),
                (OTHER, provider(&clock, &ok)),
            ],
        );
        let first = {
            let chain = Arc::clone(&chain);
            let req = request(&[codex::PROVIDER_NAME], "c:super", 1, 30_000);
            tokio::spawn(async move { chain.extract(req).await })
        };
        hang.wait_for("grandchild", |f| f.grandchild().is_some());
        let second = chain
            .extract(request(&[OTHER], "c:super", 2, 30_000))
            .await
            .expect("200");
        assert_eq!(second.status, ExtractStatus::Ok);
        let first = tokio::time::timeout(WAIT, first)
            .await
            .expect("id 1 ends in time")
            .expect("joined")
            .expect("200");
        assert_eq!(first.status, ExtractStatus::Exhausted);
        assert_eq!(
            outcomes(&first),
            vec![(codex::PROVIDER_NAME.to_owned(), AttemptOutcome::Fenced)]
        );
        assert!(gone(hang.starts()[0]), "fenced helper left running");
        assert!(
            gone(hang.grandchild().expect("pid")),
            "fenced grandchild left running"
        );
    }

    #[tokio::test]
    async fn codex_chain_step_sends_filled_prompt() {
        let clock = fake_clock();
        let fake = FakeCli::new("fill", Fake::turn(Turn::reply(ANSWER)));
        let chain = adapter(
            &clock,
            vec![(codex::PROVIDER_NAME, provider(&clock, &fake))],
        );
        let resp = chain
            .extract(request(&[codex::PROVIDER_NAME], "c:fill", 1, 30_000))
            .await
            .expect("200");
        assert_eq!(resp.status, ExtractStatus::Ok);
        let req = request(&[codex::PROVIDER_NAME], "c:fill", 1, 30_000);
        let filled = prompts().fill(&req).expect("allot_extract v1");
        let turns = fake.turns();
        let params = &turns[0]["params"];
        assert_eq!(
            params["input"][0]["text"],
            format!("{}\n\n{}", filled.system, filled.user)
        );
        assert_eq!(params["outputSchema"], filled.schema);
    }
}
