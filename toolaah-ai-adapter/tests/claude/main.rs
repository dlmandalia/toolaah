//! U1.77 (M29): the `claude:haiku` provider step, driven through a fake
//! launcher and a fake clock. Only the tree-kill tests start real processes,
//! and those are OS stand-ins, never the Claude CLI.

mod support;

mod claude {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::task::Poll;
    use std::time::Duration;

    use serde_json::json;
    use toolaah_ai_adapter::claude::{
        ClaudeProvider, Failure, MAX_STDOUT_BYTES, PROVIDER_NAME, Provider, Reply,
    };
    use toolaah_ports::{AttemptOutcome, Mono};

    use crate::support::{FakeClock, FakeLauncher, Script};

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
                ["-p", "--model", MODEL, "--output-format", "json"]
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
