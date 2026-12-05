#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! CR-057 (M29): the `openai:gpt-6-luna` step, run through the Codex CLI
//! signed in with the ChatGPT subscription (ADR-015 `codex_cli`, FR-13).
//!
//! A cold CLI start does not fit the 3.0 s step-1 cap, so the step keeps
//! long-lived `codex app-server` helpers (stdio JSON-RPC, no shell, fixed
//! arguments). [`CodexProvider::warm`] starts them before any window opens;
//! a call with no idle helper starts one inside its own deadline. Each call
//! opens an ephemeral read-only thread with the agent's tools turned off
//! ([`TOOL_FEATURES_OFF`]; a tool item kills the helper), sends the filled prompt
//! on stdin with the job's schema as `outputSchema`, and reads at most
//! 256 KiB of stdout (04-lld/01-budgets-edge row M29). The call races the
//! injected `Clock`; at the deadline, on oversize or unreadable output, on a
//! server request, when signed out or when the call is dropped, the helper's
//! whole process tree is killed. Only a helper whose turn ended cleanly goes
//! back to the pool.
//!
//! The CLI finds its own subscription login in `ai-cli-home` (03-hld-deploy
//! §1). Nothing here reads, passes, logs or creates a credential and there
//! is no API key (NFR-6, ADR-014). A helper whose `account/read` has no
//! account fails closed with [`NOT_SIGNED_IN`].

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::task::JoinSet;
use toolaah_ports::{AttemptOutcome, Clock, ExtractRequest, Mono};

use crate::chain::{CallFailure, CallFuture, CallOk, ChainProvider, PromptSource, ProviderKind};
pub use crate::claude::{Failure, LIMIT_MARKERS, ProviderFuture, Reply};

/// Provider name in `attempts[].provider` and the chain order (FR-13).
pub const PROVIDER_NAME: &str = crate::openai::PROVIDER_ID;
/// The locked model (02-prd line 5).
pub const MODEL: &str = crate::openai::MODEL;
/// The helper's arguments: the app server on stdio.
pub const ARGS: [&str; 3] = ["app-server", "--listen", "stdio://"];
/// Stdout read per call, start-up included (04-lld/01-budgets-edge row M29).
pub const MAX_STDOUT_BYTES: usize = 256 * 1024;
/// Idle helpers kept: the cloud permit pool (ADR-015 N1).
pub const POOL_SIZE: usize = 2;
/// Fixed reason when the CLI has no subscription login.
pub const NOT_SIGNED_IN: &str = "cli not signed in";
/// Longest a warm-up start may take; it runs outside any window.
pub const WARM_CAP: Duration = Duration::from_secs(60);
/// Fixed reason when the agent starts any tool item.
pub const TOOL_USED: &str = "cli used a tool";
/// Features turned off on every thread: each one gives the agent a tool.
/// Extraction needs only text; the prompt carries untrusted message text.
pub const TOOL_FEATURES_OFF: [&str; 22] = [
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
/// The only item types a turn may carry; any other item is a tool call
/// and kills the helper.
const TEXT_ITEMS: [&str; 5] = [
    "userMessage",
    "agentMessage",
    "reasoning",
    "plan",
    "contextCompaction",
];

/// The Codex step. Clones share the helper pool; dropping the last clone
/// kills every idle helper.
#[derive(Clone)]
pub struct CodexProvider {
    inner: Arc<Inner>,
}

struct Inner {
    clock: Arc<dyn Clock>,
    program: PathBuf,
    idle: Mutex<Vec<Helper>>,
}

impl fmt::Debug for CodexProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodexProvider")
            .field("provider", &PROVIDER_NAME)
            .field("program", &self.inner.program)
            .finish_non_exhaustive()
    }
}

impl CodexProvider {
    /// Builds the step from its clock and CLI path. Starts nothing.
    pub fn new(clock: Arc<dyn Clock>, program: PathBuf) -> CodexProvider {
        CodexProvider {
            inner: Arc::new(Inner {
                clock,
                program,
                idle: Mutex::new(Vec::new()),
            }),
        }
    }

    /// Starts helpers, side by side, until [`POOL_SIZE`] are idle, all
    /// within [`WARM_CAP`]. Keeps those that started; returns the first
    /// failure.
    pub async fn warm(&self) -> Result<(), Failure> {
        let inner = &self.inner;
        let start = inner.clock.monotonic();
        let deadline = start.checked_add(WARM_CAP).unwrap_or(start);
        let need = POOL_SIZE.saturating_sub(lock(&inner.idle).len());
        // Dropping the set aborts the starts, and a dropped helper is killed.
        let mut starts = JoinSet::new();
        for _ in 0..need {
            let program = inner.program.clone();
            starts.spawn(async move {
                let mut budget = MAX_STDOUT_BYTES;
                Helper::start(&program, &mut budget).await
            });
        }
        let all = async {
            let mut first = None;
            while let Some(joined) = starts.join_next().await {
                match joined.unwrap_or(Err(Fault::Spawn)) {
                    Ok(helper) => inner.put_back(helper),
                    Err(fault) => {
                        first.get_or_insert(fault);
                    }
                }
            }
            first
        };
        let first = tokio::select! {
            first = all => first,
            () = inner.clock.sleep_until(deadline) => Some(Fault::Deadline),
        };
        match first {
            Some(fault) => Err(inner.fail_fault(start, fault)),
            None => Ok(()),
        }
    }

    /// Helpers ready for a call.
    pub fn idle(&self) -> usize {
        lock(&self.inner.idle).len()
    }

    /// Runs one attempt on `prompt` with `schema` as the output schema,
    /// finished by `deadline`. Dropping the future kills the helper in use.
    pub fn call(&self, prompt: &str, schema: &Value, deadline: Mono) -> ProviderFuture {
        let inner = Arc::clone(&self.inner);
        let prompt = prompt.to_owned();
        let schema = schema.clone();
        Box::pin(async move { inner.run(prompt, schema, deadline).await })
    }
}

impl Inner {
    async fn run(&self, prompt: String, schema: Value, deadline: Mono) -> Result<Reply, Failure> {
        let start = self.clock.monotonic();
        if start >= deadline {
            return Err(self.fail(
                start,
                AttemptOutcome::Timeout,
                "deadline passed before spawn",
            ));
        }
        let work = async {
            let mut budget = MAX_STDOUT_BYTES;
            let idle = lock(&self.idle).pop();
            let mut helper = match idle {
                Some(helper) => helper,
                None => Helper::start(&self.program, &mut budget).await?,
            };
            let turn = helper.turn(&prompt, &schema, &mut budget).await;
            // A helper whose turn ended goes back; any other fault drops
            // (kills) it here.
            if matches!(turn, Ok(_) | Err(Fault::Turn(..))) {
                self.put_back(helper);
            }
            turn
        };
        let ended = tokio::select! {
            r = work => r,
            () = self.clock.sleep_until(deadline) => Err(Fault::Deadline),
        };
        let text = ended.map_err(|fault| self.fail_fault(start, fault))?;
        match judge(&text, &schema) {
            Ok(json) => Ok(Reply {
                json,
                model: MODEL.to_owned(),
                ms: elapsed_ms(&*self.clock, start),
            }),
            Err(reason) => Err(self.fail(start, AttemptOutcome::Invalid, reason)),
        }
    }

    /// Returns a helper to the pool, or kills it when the pool is full.
    fn put_back(&self, helper: Helper) {
        let mut idle = lock(&self.idle);
        if idle.len() < POOL_SIZE {
            idle.push(helper);
        }
    }

    fn fail(&self, start: Mono, outcome: AttemptOutcome, reason: &'static str) -> Failure {
        Failure {
            outcome,
            ms: elapsed_ms(&*self.clock, start),
            reason,
        }
    }

    fn fail_fault(&self, start: Mono, fault: Fault) -> Failure {
        let (outcome, reason) = fault.outcome();
        self.fail(start, outcome, reason)
    }
}

/// The step as a chain step, with its prompts.
#[derive(Clone)]
pub struct CodexChainStep {
    provider: CodexProvider,
    prompts: Arc<dyn PromptSource>,
}

impl CodexChainStep {
    /// A step that fills prompts from `prompts` and calls `provider`.
    pub fn new(provider: CodexProvider, prompts: Arc<dyn PromptSource>) -> CodexChainStep {
        CodexChainStep { provider, prompts }
    }
}

impl ChainProvider for CodexChainStep {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Cloud
    }

    fn call(&self, req: &ExtractRequest, deadline: Mono) -> CallFuture {
        let Some(filled) = self.prompts.fill(req) else {
            return Box::pin(std::future::ready(Err(CallFailure::Error)));
        };
        let prompt = format!("{}\n\n{}", filled.system, filled.user);
        let call = self.provider.call(&prompt, &filled.schema, deadline);
        Box::pin(async move {
            call.await
                .map(|reply| CallOk {
                    json: reply.json,
                    model: reply.model,
                })
                .map_err(|failure| CallFailure::from_outcome(failure.outcome))
        })
    }
}

/// Why a call or start ended without a turn result. Every fault but
/// `Turn` kills the helper (it is dropped).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    Deadline,
    Spawn,
    NotSignedIn,
    TooLarge,
    Io,
    NotJson,
    Approval,
    Tool,
    Rejected,
    Limit,
    /// The turn finished; the helper was returned to the pool.
    Turn(AttemptOutcome, &'static str),
}

impl Fault {
    fn outcome(self) -> (AttemptOutcome, &'static str) {
        match self {
            Fault::Deadline => (AttemptOutcome::Timeout, "deadline reached"),
            Fault::Spawn => (AttemptOutcome::Error, "cli spawn failed"),
            Fault::NotSignedIn => (AttemptOutcome::Error, NOT_SIGNED_IN),
            Fault::TooLarge => (AttemptOutcome::Error, "cli output over cap"),
            Fault::Io => (AttemptOutcome::Error, "cli io failed"),
            Fault::NotJson => (AttemptOutcome::Error, "cli output is not json-rpc"),
            Fault::Approval => (AttemptOutcome::Error, "cli asked for approval"),
            Fault::Tool => (AttemptOutcome::Error, TOOL_USED),
            Fault::Rejected => (AttemptOutcome::Error, "cli rejected a request"),
            Fault::Limit => (AttemptOutcome::Limit, "cli reported a limit"),
            Fault::Turn(outcome, reason) => (outcome, reason),
        }
    }
}

/// One `codex app-server` process, leader of its own process group.
/// Dropping it kills the whole tree.
struct Helper {
    child: Child,
    pid: Option<u32>,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Helper {
    /// Spawns the helper, then `initialize`, `initialized` and
    /// `account/read`. No account is [`Fault::NotSignedIn`].
    async fn start(program: &Path, budget: &mut usize) -> Result<Helper, Fault> {
        let mut command = tokio::process::Command::new(program);
        command
            .args(ARGS)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        #[cfg(windows)]
        command.creation_flags(CREATE_NEW_PROCESS_GROUP);
        let mut child = command.spawn().map_err(|_| Fault::Spawn)?;
        let pid = child.id();
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(Fault::Spawn);
        };
        let mut helper = Helper {
            child,
            pid,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 0,
        };
        let client = json!({ "name": "toolaah-ai-adapter", "version": env!("CARGO_PKG_VERSION") });
        helper
            .request("initialize", json!({ "clientInfo": client }), budget)
            .await?;
        helper.write(&json!({ "method": "initialized" })).await?;
        let account = helper.request("account/read", json!({}), budget).await?;
        if account.get("account").is_none_or(Value::is_null) {
            return Err(Fault::NotSignedIn);
        }
        Ok(helper)
    }

    /// One turn on a fresh ephemeral thread: the agent's last message text.
    async fn turn(
        &mut self,
        prompt: &str,
        schema: &Value,
        budget: &mut usize,
    ) -> Result<String, Fault> {
        let thread = self
            .request(
                "thread/start",
                json!({
                    "ephemeral": true,
                    "model": MODEL,
                    "sandbox": "read-only",
                    "approvalPolicy": "never",
                    "config": tools_off()
                }),
                budget,
            )
            .await?;
        let Some(thread_id) = thread
            .pointer("/thread/id")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            return Err(Fault::NotJson);
        };
        self.request(
            "turn/start",
            json!({
                "threadId": thread_id,
                "input": [{ "type": "text", "text": prompt }],
                "outputSchema": schema
            }),
            budget,
        )
        .await?;
        let mut text = None;
        loop {
            let msg = self.read(budget).await?;
            let Some(method) = msg.get("method").and_then(Value::as_str) else {
                continue;
            };
            if msg.get("id").is_some() {
                return Err(Fault::Approval);
            }
            if tool_item(&msg) {
                return Err(Fault::Tool);
            }
            let params = msg.get("params").unwrap_or(&Value::Null);
            if params.get("threadId").and_then(Value::as_str) != Some(thread_id.as_str()) {
                continue;
            }
            match method {
                "item/completed" => {
                    let item = params.get("item").unwrap_or(&Value::Null);
                    if item.get("type").and_then(Value::as_str) == Some("agentMessage") {
                        text = item.get("text").and_then(Value::as_str).map(str::to_owned);
                    }
                }
                "error" => {
                    let error = params.get("error").unwrap_or(&Value::Null);
                    if unauthorized(error) {
                        return Err(Fault::NotSignedIn);
                    }
                    if limited(error) {
                        return Err(Fault::Limit);
                    }
                }
                "turn/completed" => {
                    let turn = params.get("turn").unwrap_or(&Value::Null);
                    let error = turn.get("error").unwrap_or(&Value::Null);
                    if unauthorized(error) {
                        return Err(Fault::NotSignedIn);
                    }
                    // The thread is done; free it in the helper, unanswered.
                    let id = self.next();
                    self.write(&json!({
                        "id": id,
                        "method": "thread/unsubscribe",
                        "params": { "threadId": thread_id }
                    }))
                    .await?;
                    return match turn.get("status").and_then(Value::as_str) {
                        Some("completed") => text.ok_or(Fault::Turn(
                            AttemptOutcome::Invalid,
                            "turn has no agent message",
                        )),
                        _ if limited(error) => {
                            Err(Fault::Turn(AttemptOutcome::Limit, "cli reported a limit"))
                        }
                        _ => Err(Fault::Turn(AttemptOutcome::Error, "cli turn failed")),
                    };
                }
                _ => {}
            }
        }
    }

    fn next(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Sends a request and waits for its response's `result`.
    async fn request(
        &mut self,
        method: &str,
        params: Value,
        budget: &mut usize,
    ) -> Result<Value, Fault> {
        let id = self.next();
        self.write(&json!({ "id": id, "method": method, "params": params }))
            .await?;
        loop {
            let msg = self.read(budget).await?;
            if msg.get("method").is_some() {
                if msg.get("id").is_some() {
                    return Err(Fault::Approval);
                }
                if tool_item(&msg) {
                    return Err(Fault::Tool);
                }
                continue;
            }
            if msg.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            return msg.get("result").cloned().ok_or(Fault::Rejected);
        }
    }

    async fn write(&mut self, msg: &Value) -> Result<(), Fault> {
        let mut line = serde_json::to_vec(msg).map_err(|_| Fault::Io)?;
        line.push(b'\n');
        self.stdin.write_all(&line).await.map_err(|_| Fault::Io)?;
        self.stdin.flush().await.map_err(|_| Fault::Io)
    }

    /// The next non-blank stdout line as JSON, charged to `budget`.
    async fn read(&mut self, budget: &mut usize) -> Result<Value, Fault> {
        loop {
            let mut line = Vec::new();
            let limit = u64::try_from(*budget).unwrap_or(u64::MAX);
            let n = (&mut self.stdout)
                .take(limit)
                .read_until(b'\n', &mut line)
                .await
                .map_err(|_| Fault::Io)?;
            *budget = budget.saturating_sub(n);
            if !line.ends_with(b"\n") {
                return Err(if *budget == 0 {
                    Fault::TooLarge
                } else {
                    Fault::Io
                });
            }
            if line.trim_ascii().is_empty() {
                continue;
            }
            return serde_json::from_slice(&line).map_err(|_| Fault::NotJson);
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            return;
        }
        if let Some(pid) = self.pid {
            kill_group(pid);
        }
        // The group kill covers the child too; this is the backstop.
        let _ = self.child.start_kill();
    }
}

/// The `thread/start` config overrides: [`TOOL_FEATURES_OFF`], no web
/// search and no MCP servers.
fn tools_off() -> Value {
    let mut config: Map<String, Value> = TOOL_FEATURES_OFF
        .iter()
        .map(|f| (format!("features.{f}"), Value::Bool(false)))
        .collect();
    config.insert("web_search".to_owned(), json!("disabled"));
    config.insert("mcp_servers".to_owned(), json!({}));
    Value::Object(config)
}

/// An `item/started` or `item/completed` of any thread, a sub-agent's
/// included, whose item is not one of [`TEXT_ITEMS`].
fn tool_item(msg: &Value) -> bool {
    let method = msg.get("method").and_then(Value::as_str);
    if !matches!(method, Some("item/started" | "item/completed")) {
        return false;
    }
    let kind = msg.pointer("/params/item/type").and_then(Value::as_str);
    !kind.is_some_and(|k| TEXT_ITEMS.contains(&k))
}

/// A 401 or `unauthorized` in a turn error: the login is missing or dead.
fn unauthorized(error: &Value) -> bool {
    let info = error.get("codexErrorInfo").unwrap_or(&Value::Null);
    info.as_str() == Some("unauthorized") || http_status(info) == Some(401)
}

/// A usage or rate limit in a turn error.
fn limited(error: &Value) -> bool {
    let info = error.get("codexErrorInfo").unwrap_or(&Value::Null);
    if matches!(
        info.as_str(),
        Some("usageLimitExceeded" | "rateLimitExceeded")
    ) || http_status(info) == Some(429)
    {
        return true;
    }
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    LIMIT_MARKERS.iter().any(|m| message.contains(m))
}

/// `httpStatusCode` inside a one-key `codexErrorInfo` object.
fn http_status(info: &Value) -> Option<u64> {
    info.as_object()?
        .values()
        .find_map(|v| v.get("httpStatusCode").and_then(Value::as_u64))
}

/// The agent text as a compact JSON object with every top-level `required`
/// key of `schema`.
fn judge(text: &str, schema: &Value) -> Result<String, &'static str> {
    let Ok(object) = serde_json::from_str::<Map<String, Value>>(unfence(text)) else {
        return Err("reply is not a json object");
    };
    let complete = schema
        .get("required")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
        .all(|k| object.contains_key(k));
    if !complete {
        return Err("reply misses a required key");
    }
    serde_json::to_string(&object).map_err(|_| "json encode failed")
}

/// Trims `text` and strips one surrounding ```` ``` ```` or ```` ```json ```` fence.
fn unfence(text: &str) -> &str {
    let t = text.trim();
    let Some(body) = t.strip_prefix("```").and_then(|r| r.strip_suffix("```")) else {
        return t;
    };
    body.strip_prefix("json").unwrap_or(body).trim()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn elapsed_ms(clock: &dyn Clock, start: Mono) -> u32 {
    let d = clock
        .monotonic()
        .as_duration()
        .saturating_sub(start.as_duration());
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
}

/// `CREATE_NEW_PROCESS_GROUP` (Win32 process creation flag).
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// Kills process group `pid` (the helper was started as its leader).
#[cfg(unix)]
fn kill_group(pid: u32) {
    // `--` is required: procps-ng 4.0.4 `kill -KILL -<pgid>` signals nothing.
    let _ = std::process::Command::new("kill")
        .args(["-KILL", "--", &format!("-{pid}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Kills `pid` and every process it started.
#[cfg(windows)]
fn kill_group(pid: u32) {
    let _ = std::process::Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
