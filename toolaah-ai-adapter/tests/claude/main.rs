//! U1.77 (M29): the `claude:haiku` provider step, driven through a fake
//! launcher and a fake clock. Only the tree-kill tests start real processes,
//! and those are OS stand-ins, never the Claude CLI. CR-058 adds the warm
//! spare helpers; only the ignored `live` test starts the real CLI.

mod live;
mod support;

mod claude {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::task::Poll;
    use std::time::Duration;

    use serde_json::{Value, json};
    use toolaah_ai_adapter::chain::{ChainAdapter, ChainProvider, FilePrompts, PromptSource};
    use toolaah_ai_adapter::claude::{
        self, ClaudeChainStep, ClaudeProvider, Failure, MAX_STDOUT_BYTES, NOT_SIGNED_IN,
        PROVIDER_NAME, Provider, ProviderFuture, Reply, TOOL_USED,
    };
    use toolaah_ports::{
        AiAdapter, AttemptOutcome, ChainStep, ExtractRequest, ExtractResponse, ExtractStatus, Mono,
    };

    use crate::support::{FakeClock, FakeLauncher, Script, lines};

    const PROGRAM: &str = "/opt/toolaah/bin/claude";
    const MODEL: &str = "claude-haiku-4-5";
    const PROMPT: &str = "Read the leftover text and fill the wa_intent schema: need 5 bags urea";
    const GOOD: &str = r#"{"intent":"buy","qty":5}"#;

    fn deadline() -> Mono {
        Mono::from_duration(Duration::from_secs(30))
    }

    /// The CLI's `--output-format json` envelope around `result`.
    fn envelope(is_error: bool, result: &str) -> Vec<u8> {
        json!({
            "type": "result",
            "subtype": if is_error { "error" } else { "success" },
            "is_error": is_error,
            "result": result,
            "session_id": "00000000-0000-0000-0000-000000000000"
        })
        .to_string()
        .into_bytes()
    }

    fn sentinel() -> String {
        ["SENTINEL", "-CRED", "-7f3a"].concat()
    }

    fn provider(clock: &FakeClock, launcher: &Arc<FakeLauncher>) -> ClaudeProvider {
        ClaudeProvider::new(
            Arc::new(clock.clone()),
            PathBuf::from(PROGRAM),
            MODEL.to_owned(),
            Arc::clone(launcher) as _,
        )
    }

    fn expect_ok(r: Result<Reply, Failure>) -> Reply {
        match r {
            Ok(reply) => reply,
            Err(f) => panic!("expected a reply, got {f:?}"),
        }
    }

    fn expect_fail(r: Result<Reply, Failure>) -> Failure {
        match r {
            Ok(reply) => panic!("expected a failure, got {reply:?}"),
            Err(f) => f,
        }
    }

    #[tokio::test]
    async fn at_fr_13_a() {
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        launcher.push(Script::ok(envelope(false, GOOD)));
        let mut providers: HashMap<String, Arc<dyn Provider>> = HashMap::new();
        providers.insert(
            PROVIDER_NAME.to_owned(),
            Arc::new(provider(&clock, &launcher)),
        );

        let step = providers.get("claude:haiku").cloned();
        let Some(step) = step else {
            panic!("claude:haiku is not registered under its wire name");
        };
        assert_eq!(step.name(), "claude:haiku");
        let reply = expect_ok(step.call(PROMPT, deadline()).await);
        assert_eq!(reply.json, GOOD);
        assert_eq!(reply.model, MODEL);
        assert_eq!(launcher.live(), 0);
    }

    #[tokio::test]
    async fn at_nfr_6_a() {
        let secret = sentinel();
        let leak = format!("{secret} {PROMPT}");
        let cases = [
            Script::failed(leak.clone(), leak.clone()),
            Script::failed(Vec::new(), format!("rate limit reached {leak}")),
            Script::ok(envelope(false, &format!("not json {leak}"))),
            Script::ok(leak.repeat(MAX_STDOUT_BYTES / leak.len() + 2)),
            Script::ok(envelope(true, &leak)),
        ];
        let expected = [
            AttemptOutcome::Error,
            AttemptOutcome::Limit,
            AttemptOutcome::Invalid,
            AttemptOutcome::Error,
            AttemptOutcome::Error,
        ];
        for (script, outcome) in cases.into_iter().zip(expected) {
            let clock = FakeClock::new();
            let launcher = FakeLauncher::new(&clock);
            launcher.push(script);
            let p = provider(&clock, &launcher);
            let f = expect_fail(p.call(PROMPT, deadline()).await);
            assert_eq!(f.outcome, outcome);

            let spawned = launcher.spawned();
            assert_eq!(spawned.len(), 1);
            assert_eq!(spawned[0].stdin, PROMPT.as_bytes());
            assert_eq!(
                spawned[0].args,
                [
                    "-p",
                    "--model",
                    MODEL,
                    "--output-format",
                    "json",
                    "--tools",
                    "",
                    "--strict-mcp-config",
                    "--no-session-persistence"
                ]
            );
            assert!(spawned[0].args.iter().all(|a| !a.contains("urea")));

            let debug = format!("{f:?}");
            let display = f.to_string();
            for shown in [&debug, &display] {
                assert!(
                    !shown.contains(&secret),
                    "failure leaks the sentinel: {shown}"
                );
                assert!(!shown.contains(PROMPT), "failure leaks the prompt: {shown}");
                assert!(
                    !shown.contains("urea"),
                    "failure leaks message text: {shown}"
                );
            }
            assert_eq!(launcher.live(), 0);
        }
    }

    #[tokio::test]
    async fn claude_implements_port_against_mock() {
        let cases = [
            (GOOD.to_owned(), Duration::from_millis(1234)),
            (
                "```json\n{ \"intent\": \"buy\",\n  \"qty\": 5 }\n```\n".to_owned(),
                Duration::from_millis(870),
            ),
            (
                "```\n{\"intent\":\"buy\",\"qty\":5}\n```".to_owned(),
                Duration::ZERO,
            ),
        ];
        for (result, took) in cases {
            let clock = FakeClock::new();
            let launcher = FakeLauncher::new(&clock);
            launcher.push(Script::Exit {
                ok: true,
                stdout: envelope(false, &result),
                stderr: Vec::new(),
                took,
            });
            let step: Arc<dyn Provider> = Arc::new(provider(&clock, &launcher));
            let reply = expect_ok(step.call(PROMPT, deadline()).await);
            assert_eq!(reply.json, GOOD);
            assert_eq!(reply.model, MODEL);
            assert_eq!(u128::from(reply.ms), took.as_millis());
            let spawned = launcher.spawned();
            assert_eq!(spawned.len(), 1);
            assert_eq!(spawned[0].program, PathBuf::from(PROGRAM));
            assert_eq!(launcher.live(), 0);
            assert_eq!(launcher.kills(), 0);
        }
    }

    /// Runs one failing call and checks the outcome, that nothing is left
    /// running, and that the same provider then succeeds.
    async fn fails_then_recovers(script: Script, outcome: AttemptOutcome) {
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        launcher.push(script);
        let p = provider(&clock, &launcher);
        let f = expect_fail(p.call(PROMPT, deadline()).await);
        assert_eq!(f.outcome, outcome);
        assert_eq!(launcher.live(), 0);

        launcher.push(Script::ok(envelope(false, GOOD)));
        let reply = expect_ok(p.call(PROMPT, deadline()).await);
        assert_eq!(reply.json, GOOD);
        assert_eq!(launcher.live(), 0);
    }

    #[tokio::test]
    async fn claude_errors_typed_zero_writes() {
        fails_then_recovers(Script::SpawnFails, AttemptOutcome::Error).await;
        fails_then_recovers(Script::failed("", "boom"), AttemptOutcome::Error).await;
        fails_then_recovers(
            Script::failed("", "Claude AI usage limit reached|1795000000"),
            AttemptOutcome::Limit,
        )
        .await;
        fails_then_recovers(
            Script::failed(envelope(true, "API Error: 429 Too Many Requests"), ""),
            AttemptOutcome::Limit,
        )
        .await;
        fails_then_recovers(
            Script::ok(envelope(true, "Rate Limit exceeded")),
            AttemptOutcome::Limit,
        )
        .await;
        fails_then_recovers(Script::ok(envelope(true, "boom")), AttemptOutcome::Error).await;
        fails_then_recovers(Script::ok(envelope(false, "[1]")), AttemptOutcome::Invalid).await;
        fails_then_recovers(
            Script::ok(envelope(false, "\"x\"")),
            AttemptOutcome::Invalid,
        )
        .await;
        fails_then_recovers(Script::ok(envelope(false, "{")), AttemptOutcome::Invalid).await;
        fails_then_recovers(
            Script::ok("plain text, not an envelope"),
            AttemptOutcome::Invalid,
        )
        .await;
        fails_then_recovers(Script::ok(r#"{"is_error":false}"#), AttemptOutcome::Invalid).await;
        fails_then_recovers(
            Script::ok(vec![b' '; MAX_STDOUT_BYTES + 1]),
            AttemptOutcome::Error,
        )
        .await;

        // Exactly at the cap is still read and judged.
        let mut at_cap = envelope(false, GOOD);
        at_cap.resize(MAX_STDOUT_BYTES, b' ');
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        launcher.push(Script::ok(at_cap));
        let reply = expect_ok(provider(&clock, &launcher).call(PROMPT, deadline()).await);
        assert_eq!(reply.json, GOOD);

        // A CLI that never answers: the deadline kills it.
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        launcher.push(Script::Hang);
        let p = provider(&clock, &launcher);
        let mut fut = p.call(PROMPT, deadline());
        let pending =
            std::future::poll_fn(|cx| Poll::Ready(fut.as_mut().poll(cx).is_pending())).await;
        assert!(pending);
        assert_eq!(launcher.live(), 1);
        clock.advance(Duration::from_secs(30));
        let f = expect_fail(fut.await);
        assert_eq!(f.outcome, AttemptOutcome::Timeout);
        assert_eq!(f.ms, 30_000);
        assert_eq!(launcher.kills(), 1);
        assert_eq!(launcher.live(), 0);
        launcher.push(Script::ok(envelope(false, GOOD)));
        expect_ok(
            p.call(PROMPT, Mono::from_duration(Duration::from_secs(60)))
                .await,
        );

        // A deadline already passed: no spawn at all.
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        clock.advance(Duration::from_secs(31));
        let p = provider(&clock, &launcher);
        let f = expect_fail(p.call(PROMPT, deadline()).await);
        assert_eq!(f.outcome, AttemptOutcome::Timeout);
        assert_eq!(f.ms, 0);
        assert!(launcher.spawned().is_empty());
        assert_eq!(launcher.live(), 0);

        // The chain drops the call mid-run: the guard kills the tree.
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        launcher.push(Script::Hang);
        let p = provider(&clock, &launcher);
        let mut fut = p.call(PROMPT, deadline());
        let pending =
            std::future::poll_fn(|cx| Poll::Ready(fut.as_mut().poll(cx).is_pending())).await;
        assert!(pending);
        assert_eq!(launcher.live(), 1);
        drop(fut);
        assert_eq!(launcher.kills(), 1);
        assert_eq!(launcher.live(), 0);
        launcher.push(Script::ok(envelope(false, GOOD)));
        expect_ok(p.call(PROMPT, deadline()).await);
    }

    // ---------- CR-058: warm spare helpers ----------

    /// The ADR-015 cloud window and a full step-1 cap: step 2 gets the rest.
    const WINDOW: Duration = Duration::from_millis(5_450);
    const S1: Duration = Duration::from_millis(3_000);
    /// The measured cold start of `claude -p` (evidence/U2.13 defects §7).
    const STARTUP: Duration = Duration::from_millis(6_600);
    /// The measured model time once the CLI is up (`duration_api_ms`).
    const ANSWER_TIME: Duration = Duration::from_millis(1_200);
    /// How far the test moves the fake clock between polls.
    const STEP: Duration = Duration::from_millis(50);

    /// The stream a signed-in helper writes for `result`.
    fn stream(is_error: bool, result: &str) -> Vec<u8> {
        lines(&[
            json!({ "type": "system", "subtype": "init", "tools": [], "mcp_servers": [] }),
            json!({
                "type": "assistant",
                "message": { "role": "assistant", "content": [
                    { "type": "thinking", "thinking": "..." },
                    { "type": "text", "text": result }
                ] }
            }),
            json!({ "type": "rate_limit_event", "rate_limit_info": { "status": "allowed" } }),
            json!({
                "type": "result",
                "subtype": "success",
                "is_error": is_error,
                "result": result,
                "duration_api_ms": 1191
            }),
        ])
    }

    fn slow_helper(stdout: Vec<u8>) -> Script {
        Script::Helper {
            startup: STARTUP,
            answer: ANSWER_TIME,
            stdout,
            stderr: Vec::new(),
            ok: true,
            linger: true,
        }
    }

    fn after(clock: &FakeClock, d: Duration) -> Mono {
        Mono::from_duration(clock_now(clock) + d)
    }

    fn clock_now(clock: &FakeClock) -> Duration {
        use toolaah_ports::Clock;
        clock.monotonic().as_duration()
    }

    /// Polls `fut`, moving the fake clock `STEP` at a time, until it ends.
    async fn drive(clock: &FakeClock, mut fut: ProviderFuture) -> Result<Reply, Failure> {
        for _ in 0..10_000 {
            if let Poll::Ready(r) =
                std::future::poll_fn(|cx| Poll::Ready(fut.as_mut().poll(cx))).await
            {
                return r;
            }
            tokio::task::yield_now().await;
            clock.advance(STEP);
        }
        panic!("the call never ended");
    }

    /// Lets background tasks (the refill) run until `done` holds.
    async fn settle(what: &str, done: impl Fn() -> bool) {
        for _ in 0..1_000 {
            if done() {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("timed out waiting for {what}");
    }

    /// The one stream-json user message holding `prompt`.
    fn user_message(prompt: &str) -> Vec<u8> {
        let mut line = json!({
            "type": "user",
            "message": { "role": "user", "content": [{ "type": "text", "text": prompt }] }
        })
        .to_string()
        .into_bytes();
        line.push(b'\n');
        line
    }

    #[test]
    fn claude_helper_args_tools_off_stream_json() {
        let args = claude::helper_args(MODEL);
        assert_eq!(
            args,
            [
                "-p",
                "--model",
                MODEL,
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
                "--tools",
                "",
                "--strict-mcp-config",
                "--no-session-persistence"
            ]
        );
        let tools = args.iter().position(|a| a == "--tools").expect("--tools");
        assert_eq!(
            args[tools + 1],
            "",
            "--tools \"\" turns every built-in tool off"
        );
        assert_eq!(claude::POOL_SIZE, 2);
    }

    #[tokio::test]
    async fn claude_cold_start_misses_window_warm_helper_fits() {
        let remainder = WINDOW - S1;
        assert_eq!(remainder, Duration::from_millis(2_450));

        // Cold: no spare, so the call starts the CLI inside its 2.45 s.
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        launcher.push(slow_helper(stream(false, GOOD)));
        let p = provider(&clock, &launcher);
        let f = expect_fail(drive(&clock, p.call(PROMPT, after(&clock, remainder))).await);
        assert_eq!(f.outcome, AttemptOutcome::Timeout);
        assert_eq!(f.reason, "deadline reached");
        assert_eq!(u128::from(f.ms), remainder.as_millis());
        assert_eq!(launcher.kills(), 1);
        assert_eq!(launcher.live(), 0);

        // Warm: the start-up is paid before the window opens.
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        for _ in 0..4 {
            launcher.push(slow_helper(stream(false, GOOD)));
        }
        let p = provider(&clock, &launcher);
        p.warm().await.expect("warm");
        assert_eq!(p.idle(), claude::POOL_SIZE);
        clock.advance(STARTUP);
        let window_opens = clock_now(&clock);
        for _ in 0..claude::POOL_SIZE {
            let reply = expect_ok(drive(&clock, p.call(PROMPT, after(&clock, remainder))).await);
            assert_eq!(reply.json, GOOD);
            assert_eq!(reply.model, MODEL);
            assert!(
                u128::from(reply.ms) < remainder.as_millis(),
                "warm call took {} ms",
                reply.ms
            );
        }
        // Both calls ran on spares started before the window: no helper
        // started inside it on the call's path.
        let spawned_at = launcher.spawned_at();
        for (index, bytes) in launcher.writes() {
            assert!(
                spawned_at[index] < window_opens,
                "helper {index} started in the window"
            );
            assert_eq!(bytes, user_message(PROMPT));
        }
        assert_eq!(launcher.writes().len(), claude::POOL_SIZE);
    }

    #[tokio::test]
    async fn claude_helper_serves_one_request_and_is_replaced() {
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        for _ in 0..4 {
            launcher.push(Script::helper(stream(false, GOOD)));
        }
        let p = provider(&clock, &launcher);
        p.warm().await.expect("warm");
        assert_eq!(launcher.spawned().len(), claude::POOL_SIZE);
        assert!(launcher.writes().is_empty(), "warm-up sends no prompt");

        for call in 1..=2 {
            let reply = expect_ok(p.call(PROMPT, deadline()).await);
            assert_eq!(reply.json, GOOD);
            settle("the replacement spare", || {
                launcher.spawned().len() == claude::POOL_SIZE + call
            })
            .await;
            assert_eq!(
                p.idle(),
                claude::POOL_SIZE,
                "pool back to full after call {call}"
            );
        }
        // Two calls, two helpers, one message each; each served helper is
        // gone once its result was read.
        let writes = launcher.writes();
        assert_eq!(writes.len(), 2);
        assert_ne!(writes[0].0, writes[1].0, "a helper was reused");
        for (index, _) in &writes {
            assert!(
                launcher.is_dead(*index),
                "served helper {index} still running"
            );
        }
        for cmd in launcher.spawned() {
            assert_eq!(cmd.args, claude::helper_args(MODEL));
            assert!(cmd.stdin.is_empty(), "a spare starts with no prompt");
        }
        assert_eq!(launcher.live(), claude::POOL_SIZE);
    }

    #[tokio::test]
    async fn claude_dropping_provider_kills_idle_spares() {
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        let p = provider(&clock, &launcher);
        p.warm().await.expect("warm");
        assert_eq!(launcher.live(), claude::POOL_SIZE);
        let clone = p.clone();
        drop(p);
        assert_eq!(launcher.live(), claude::POOL_SIZE, "a clone keeps the pool");
        drop(clone);
        assert_eq!(launcher.live(), 0);
        assert_eq!(launcher.kills(), claude::POOL_SIZE);
    }

    #[tokio::test]
    async fn claude_dropped_warm_call_kills_its_tree() {
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        launcher.push(Script::helper(Vec::new()));
        launcher.push(Script::helper(Vec::new()));
        let p = provider(&clock, &launcher);
        p.warm().await.expect("warm");
        let mut fut = p.call(PROMPT, deadline());
        let pending =
            std::future::poll_fn(|cx| Poll::Ready(fut.as_mut().poll(cx).is_pending())).await;
        assert!(pending);
        let served = launcher.writes()[0].0;
        assert!(!launcher.is_dead(served));
        drop(fut);
        assert!(
            launcher.is_dead(served),
            "dropped call left its helper running"
        );
    }

    #[tokio::test]
    async fn claude_warm_timeout_kills_tree() {
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        launcher.push(Script::helper(Vec::new()));
        launcher.push(Script::helper(Vec::new()));
        let p = provider(&clock, &launcher);
        p.warm().await.expect("warm");
        let f = expect_fail(drive(&clock, p.call(PROMPT, after(&clock, WINDOW - S1))).await);
        assert_eq!(f.outcome, AttemptOutcome::Timeout);
        assert_eq!(f.reason, "deadline reached");
        let served = launcher.writes()[0].0;
        assert!(launcher.is_dead(served), "timed-out helper left running");
    }

    /// One call on a warm spare playing `stdout`; returns the failure and
    /// checks the served helper is gone.
    async fn warm_fail(script: Script) -> Failure {
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        launcher.push(script);
        let p = provider(&clock, &launcher);
        p.warm().await.expect("warm");
        let f = expect_fail(p.call(PROMPT, deadline()).await);
        let served = launcher.writes()[0].0;
        assert!(
            launcher.is_dead(served),
            "failed helper left running: {f:?}"
        );
        for shown in [format!("{f:?}"), f.to_string(), format!("{p:?}")] {
            assert!(!shown.contains("urea"), "leaks message text: {shown}");
        }
        f
    }

    #[tokio::test]
    async fn claude_tool_use_kills_tree_and_is_error() {
        let tool_use = json!({
            "type": "assistant",
            "message": { "role": "assistant", "content": [
                { "type": "text", "text": GOOD },
                { "type": "tool_use", "id": "t1", "name": "Read", "input": { "file_path": "~/.claude/.credentials.json" } }
            ] }
        });
        let server_tool = json!({
            "type": "assistant",
            "message": { "content": [{ "type": "server_tool_use", "name": "web_search" }] }
        });
        let tool_result = json!({
            "type": "user",
            "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "t1" }] }
        });
        for line in [tool_use, server_tool, tool_result] {
            // The tool line comes first: the result after it is never read.
            let mut stdout = lines(&[line]);
            stdout.extend(stream(false, GOOD));
            let f = warm_fail(Script::helper(stdout)).await;
            assert_eq!(f.outcome, AttemptOutcome::Error);
            assert_eq!(f.reason, TOOL_USED);
        }
    }

    #[tokio::test]
    async fn claude_unexpected_line_kills_tree() {
        let unknown = lines(&[json!({ "type": "control_request", "request": {} })]);
        for stdout in [unknown, b"not stream-json\n".to_vec()] {
            let f = warm_fail(Script::helper(stdout)).await;
            assert_eq!(f.outcome, AttemptOutcome::Error);
            assert_eq!(f.reason, "cli output is unexpected");
        }
    }

    #[tokio::test]
    async fn claude_warm_result_is_judged_like_cold() {
        let f = warm_fail(Script::helper(stream(
            true,
            "Not logged in · Please run /login",
        )))
        .await;
        assert_eq!(
            (f.outcome, f.reason),
            (AttemptOutcome::Error, NOT_SIGNED_IN)
        );
        let f = warm_fail(Script::helper(stream(
            true,
            "API Error: 429 Too Many Requests",
        )))
        .await;
        assert_eq!(f.outcome, AttemptOutcome::Limit);
        let f = warm_fail(Script::helper(stream(true, "boom"))).await;
        assert_eq!(
            (f.outcome, f.reason),
            (AttemptOutcome::Error, "cli reported an error")
        );
        let f = warm_fail(Script::helper(stream(false, "[1]"))).await;
        assert_eq!(f.outcome, AttemptOutcome::Invalid);
        let f = warm_fail(Script::helper(vec![b' '; MAX_STDOUT_BYTES + 1])).await;
        assert_eq!(
            (f.outcome, f.reason),
            (AttemptOutcome::Error, "cli output over cap")
        );

        // A spare that died while idle: its stream ends with no result.
        let dead = |ok: bool, stderr: &str| Script::Helper {
            startup: Duration::ZERO,
            answer: Duration::ZERO,
            stdout: Vec::new(),
            stderr: stderr.as_bytes().to_vec(),
            ok,
            linger: false,
        };
        let f = warm_fail(dead(false, "")).await;
        assert_eq!(
            (f.outcome, f.reason),
            (AttemptOutcome::Error, "cli exited non-zero")
        );
        let f = warm_fail(dead(false, "Claude AI usage limit reached")).await;
        assert_eq!(f.outcome, AttemptOutcome::Limit);
        let f = warm_fail(dead(true, "")).await;
        assert_eq!(f.outcome, AttemptOutcome::Invalid);

        // A fenced result is unwrapped, as on the cold path.
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        launcher.push(Script::helper(stream(
            false,
            &format!("```json\n{GOOD}\n```"),
        )));
        let p = provider(&clock, &launcher);
        p.warm().await.expect("warm");
        assert_eq!(expect_ok(p.call(PROMPT, deadline()).await).json, GOOD);
    }

    #[tokio::test]
    async fn claude_warm_spawn_failure_is_error() {
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        launcher.push(Script::SpawnFails);
        let p = provider(&clock, &launcher);
        let f = p.warm().await.expect_err("spawn fails");
        assert_eq!(
            (f.outcome, f.reason),
            (AttemptOutcome::Error, "cli spawn failed")
        );
        assert_eq!(p.idle(), 0);
    }

    // ---------- through the chain: permits and the attempt fence ----------

    /// A job C answer with the schema's required keys.
    const ANSWER: &str =
        r#"{"allocations":[],"confidence":0.9,"delivery_date":null,"unsure_fields":[]}"#;

    fn prompts() -> Arc<dyn PromptSource> {
        Arc::new(FilePrompts::new(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../prompts"),
        ))
    }

    fn request(claim_key: &str, attempt_id: i32, window_ms: u32) -> ExtractRequest {
        let mut req = ExtractRequest::default();
        req.job = "allot_extract".to_owned();
        req.prompt_ver = "v1".to_owned();
        req.schema_ver = "v1".to_owned();
        req.input = r#"{"file":"a.xlsx","sheets":[]}"#.to_owned();
        req.ctx = "{}".to_owned();
        req.chain = vec![ChainStep::new(PROVIDER_NAME, None)];
        req.claim_key = claim_key.to_owned();
        req.attempt_id = attempt_id;
        req.cloud_window_ms = window_ms;
        req.local_deadline_ms = 30_000;
        req
    }

    fn adapter(clock: &FakeClock, p: &ClaudeProvider) -> Arc<ChainAdapter> {
        let step: Arc<dyn ChainProvider> = Arc::new(ClaudeChainStep::new(p.clone(), prompts()));
        let map = HashMap::from([(PROVIDER_NAME.to_owned(), step)]);
        Arc::new(ChainAdapter::new(Arc::new(clock.clone()), map))
    }

    fn outcomes(resp: &ExtractResponse) -> Vec<AttemptOutcome> {
        resp.attempts.iter().map(|a| a.outcome).collect()
    }

    #[tokio::test]
    async fn claude_fenced_lower_attempt_id_takes_no_spare() {
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        for _ in 0..3 {
            launcher.push(Script::helper(stream(false, ANSWER)));
        }
        let p = provider(&clock, &launcher);
        p.warm().await.expect("warm");
        let chain = adapter(&clock, &p);
        let newer = chain
            .extract(request("c:fence", 2, 30_000))
            .await
            .expect("200");
        assert_eq!(newer.status, ExtractStatus::Ok);
        assert_eq!(newer.json.as_deref(), Some(ANSWER));
        settle("the replacement spare", || launcher.spawned().len() == 3).await;
        let older = chain
            .extract(request("c:fence", 1, 30_000))
            .await
            .expect("200");
        assert_eq!(older.status, ExtractStatus::Exhausted);
        assert_eq!(outcomes(&older), vec![AttemptOutcome::Fenced]);
        tokio::task::yield_now().await;
        assert_eq!(launcher.writes().len(), 1, "the fenced call wrote a prompt");
        assert_eq!(
            launcher.spawned().len(),
            3,
            "the fenced call started a helper"
        );
        assert_eq!(p.idle(), claude::POOL_SIZE);
    }

    #[tokio::test]
    async fn claude_busy_when_cloud_pool_is_full() {
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        // Two spares that never answer hold both cloud permits.
        launcher.push(Script::helper(Vec::new()));
        launcher.push(Script::helper(Vec::new()));
        let p = provider(&clock, &launcher);
        p.warm().await.expect("warm");
        let chain = adapter(&clock, &p);
        let mut held = Vec::new();
        for key in ["c:busy:1", "c:busy:2"] {
            let chain = Arc::clone(&chain);
            let req = request(key, 1, 30_000);
            held.push(tokio::spawn(async move { chain.extract(req).await }));
        }
        settle("two calls on spares", || launcher.writes().len() == 2).await;
        settle("two replacements", || launcher.spawned().len() == 4).await;
        let resp = chain
            .extract(request("c:busy:3", 1, 1_000))
            .await
            .expect("200");
        assert_eq!(outcomes(&resp), vec![AttemptOutcome::Busy]);
        tokio::task::yield_now().await;
        assert_eq!(launcher.writes().len(), 2, "a busy call wrote a prompt");
        assert_eq!(launcher.spawned().len(), 4, "a busy call started a helper");
        assert_eq!(p.idle(), claude::POOL_SIZE, "a busy call took a spare");
        for h in held {
            h.abort();
            let _ = h.await;
        }
        settle("held helpers killed", || {
            launcher.live() == claude::POOL_SIZE
        })
        .await;
    }

    #[tokio::test]
    async fn claude_chain_step_writes_filled_prompt_as_one_message() {
        let clock = FakeClock::new();
        let launcher = FakeLauncher::new(&clock);
        launcher.push(Script::helper(stream(false, ANSWER)));
        let p = provider(&clock, &launcher);
        p.warm().await.expect("warm");
        let resp = adapter(&clock, &p)
            .extract(request("c:fill", 1, 30_000))
            .await
            .expect("200");
        assert_eq!(resp.status, ExtractStatus::Ok);
        let filled = prompts()
            .fill(&request("c:fill", 1, 30_000))
            .expect("allot_extract v1");
        let prompt = format!("{}\n\n{}", filled.system, filled.user);
        let writes = launcher.writes();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].1, user_message(&prompt));
        let msg: Value = serde_json::from_slice(&writes[0].1).expect("json");
        assert_eq!(msg["message"]["content"][0]["text"], prompt);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn claude_kill_tree_reaps_grandchild() {
        use toolaah_ai_adapter::claude::{CliCommand, CliLauncher, Launcher};

        // `sh` is the direct child; the background `sleep` is the grandchild.
        let launcher = CliLauncher;
        let mut child = match launcher.spawn(CliCommand {
            program: PathBuf::from("sh"),
            args: vec![
                "-c".to_owned(),
                "sleep 300 </dev/null >/dev/null 2>&1 & echo $!; wait".to_owned(),
            ],
            stdin: Vec::new(),
        }) {
            Ok(c) => c,
            Err(e) => panic!("spawn sh: {e}"),
        };
        let pid = read_pid(&mut *child).await;
        assert!(unix_alive(pid), "grandchild {pid} should be running");

        child.kill_tree();
        let exited = child.wait().await;
        assert!(matches!(exited, Ok(false)), "direct child: {exited:?}");
        // SIGKILL lands at once; init may take a moment to reap the zombie.
        let gone = (0..200).any(|_| !unix_alive(pid));
        assert!(gone, "grandchild {pid} outlived the tree kill");
    }

    /// True while `pid` exists and is not a zombie.
    #[cfg(unix)]
    fn unix_alive(pid: u32) -> bool {
        let out = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output();
        match out {
            Ok(o) => {
                let stat = String::from_utf8_lossy(&o.stdout);
                let stat = stat.trim();
                !stat.is_empty() && !stat.starts_with('Z')
            }
            Err(e) => panic!("ps: {e}"),
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn claude_kill_tree_reaps_grandchild() {
        use toolaah_ai_adapter::claude::{CliCommand, CliLauncher, Launcher};

        // `powershell` is the direct child; the long `ping` is the grandchild.
        let script = "$p = Start-Process -FilePath ping.exe -ArgumentList '-n','300','127.0.0.1' \
                      -PassThru -WindowStyle Hidden; [Console]::Out.WriteLine($p.Id); \
                      [Console]::Out.Flush(); Wait-Process -Id $p.Id";
        let launcher = CliLauncher;
        let mut child = match launcher.spawn(CliCommand {
            program: PathBuf::from("powershell"),
            args: vec![
                "-NoProfile".to_owned(),
                "-NonInteractive".to_owned(),
                "-Command".to_owned(),
                script.to_owned(),
            ],
            stdin: Vec::new(),
        }) {
            Ok(c) => c,
            Err(e) => panic!("spawn powershell: {e}"),
        };
        let pid = read_pid(&mut *child).await;
        assert!(windows_alive(pid), "grandchild {pid} should be running");

        child.kill_tree();
        let exited = child.wait().await;
        assert!(matches!(exited, Ok(false)), "direct child: {exited:?}");
        let gone = (0..50).any(|_| !windows_alive(pid));
        assert!(gone, "grandchild {pid} outlived the tree kill");
    }

    /// True while `tasklist` lists `pid`.
    #[cfg(windows)]
    fn windows_alive(pid: u32) -> bool {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output();
        match out {
            Ok(o) => String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")),
            Err(e) => panic!("tasklist: {e}"),
        }
    }

    /// Reads the stand-in's first stdout line: the grandchild PID.
    async fn read_pid(child: &mut dyn toolaah_ai_adapter::claude::Process) -> u32 {
        let mut out = Vec::new();
        while !out.contains(&b'\n') {
            match child.read_stdout().await {
                Ok(Some(chunk)) => out.extend_from_slice(&chunk),
                Ok(None) => break,
                Err(e) => panic!("read stdout: {e}"),
            }
        }
        let text = String::from_utf8_lossy(&out);
        match text.trim().parse() {
            Ok(pid) => pid,
            Err(_) => panic!("no PID in stand-in output: {text:?}"),
        }
    }
}
