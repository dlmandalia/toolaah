#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! U1.77 (M29): the `claude:haiku` provider step, the chain's fallback.
//!
//! CR-058: a cold Claude CLI start (about 6.6 s) does not fit the 5.45 s
//! cloud window, so the step keeps [`POOL_SIZE`] spare helpers:
//! `claude -p` processes started with [`helper_args`] (stream-json on stdio,
//! no shell, built-in tools and MCP servers off, no session file) that wait
//! for their one user message. [`ClaudeProvider::warm`] starts them before
//! any window opens. A call takes a spare, writes the filled prompt as one
//! stream-json user message, closes stdin and reads stdout up to the
//! `result` line. Each helper serves one request and is never reused, so
//! requests never share a session; a replacement spare starts in the
//! background, outside the caller's deadline. A call with no spare runs the
//! one-shot command inside its own deadline (`--output-format json`, the
//! prompt on stdin), as before CR-058.
//!
//! Stdout is capped at 256 KiB (04-lld/01-budgets-edge row M29). The call
//! races the injected `Clock`; at the deadline, on oversize output, on a
//! tool-use block or any line the step does not expect, on an IO error or
//! when the call is dropped, the whole CLI process tree is killed. Dropping
//! the last clone of the provider kills every spare's tree. The CLI finds
//! its own credential in `ai-cli-home` (03-hld-deploy §1); nothing here
//! reads or passes one (NFR-6).
//!
//! `ClaudeChainStep` runs the provider as a `chain::ChainProvider` step; its
//! prompt is the job's filled `system + "\n\n" + user`.

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use toolaah_ports::{AttemptOutcome, Clock, ExtractRequest, Mono};

use crate::chain::{CallFailure, CallFuture, CallOk, ChainProvider, PromptSource, ProviderKind};

/// Provider name in `attempts[].provider` and the chain order (FR-13).
pub const PROVIDER_NAME: &str = "claude:haiku";
/// Stdout buffer cap (04-lld/01-budgets-edge row M29).
pub const MAX_STDOUT_BYTES: usize = 256 * 1024;
/// Stderr is kept up to this many bytes and drained past it, so the pipe
/// never blocks the CLI.
pub const MAX_STDERR_BYTES: usize = 64 * 1024;
/// Case-insensitive markers of a rate or usage limit in CLI output.
pub const LIMIT_MARKERS: &[&str] = &["rate limit", "usage limit", "429"];
/// Case-insensitive markers of a CLI with no login, in an error result.
pub const LOGIN_MARKERS: &[&str] = &["not logged in", "please run /login"];
/// Spare helpers kept: the cloud permit pool (ADR-015 N1).
pub const POOL_SIZE: usize = 2;
/// Flags on every run: no built-in tools, no MCP servers, no session file.
pub const TOOLS_OFF: [&str; 4] = [
    "--tools",
    "",
    "--strict-mcp-config",
    "--no-session-persistence",
];
/// Fixed reason when the stream shows a tool-use block or a tool result.
pub const TOOL_USED: &str = "cli used a tool";
/// Fixed reason when the CLI has no login.
pub const NOT_SIGNED_IN: &str = "cli not signed in";
/// Assistant content blocks a reply may carry; any other block kills the
/// helper.
const TEXT_BLOCKS: [&str; 3] = ["text", "thinking", "redacted_thinking"];

/// The spare helper's arguments: one request in and out as stream-json on
/// stdio, with [`TOOLS_OFF`].
pub fn helper_args(model: &str) -> Vec<String> {
    [
        "-p",
        "--model",
        model,
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
    ]
    .into_iter()
    .chain(TOOLS_OFF)
    .map(str::to_owned)
    .collect()
}

/// A provider's reply: the model's JSON object text and the model id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    /// The JSON object, compact.
    pub json: String,
    /// The configured model id.
    pub model: String,
    /// Monotonic time from the call to its result.
    pub ms: u32,
}

/// A failed attempt. Holds only the outcome, the time and a fixed reason:
/// never CLI output, the environment or the prompt (NFR-6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failure {
    /// `Timeout`, `Limit`, `Error` or `Invalid`.
    pub outcome: AttemptOutcome,
    /// Monotonic time from the call to its result.
    pub ms: u32,
    /// Fixed description of the failure path.
    pub reason: &'static str,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} after {} ms: {}",
            self.outcome, self.ms, self.reason
        )
    }
}

/// A provider call's future, boxed by hand (`async-trait` is dev-only).
pub type ProviderFuture = Pin<Box<dyn Future<Output = Result<Reply, Failure>> + Send>>;

/// One step of the provider chain, reached by name only (FR-13).
pub trait Provider: Send + Sync {
    /// The provider's wire name.
    fn name(&self) -> &str;
    /// Runs one attempt on the filled `prompt`, finished by `deadline`.
    /// Dropping the future cancels the attempt.
    fn call(&self, prompt: &str, deadline: Mono) -> ProviderFuture;
}

/// One CLI run: program, argument list and stdin bytes. Never a shell.
#[derive(Clone, PartialEq, Eq)]
pub struct CliCommand {
    /// Program path.
    pub program: PathBuf,
    /// Arguments, passed as a list.
    pub args: Vec<String>,
    /// Bytes written to stdin, which is then closed. When empty, stdin is
    /// held open for [`Process::write_stdin`].
    pub stdin: Vec<u8>,
}

impl fmt::Debug for CliCommand {
    /// Shows the stdin length only, never the prompt.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CliCommand")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("stdin_len", &self.stdin.len())
            .finish()
    }
}

/// A process future that may borrow the process.
pub type ProcFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Starts CLI processes; tests swap in a fake.
pub trait Launcher: Send + Sync {
    /// Spawns `cmd` with piped stdio and starts writing its stdin.
    fn spawn(&self, cmd: CliCommand) -> io::Result<Box<dyn Process>>;
}

/// A running process and its tree.
pub trait Process: Send {
    /// The next stdout chunk, or `None` at end of stream.
    fn read_stdout(&mut self) -> ProcFuture<'_, io::Result<Option<Vec<u8>>>>;
    /// Stderr once it closes, at most `MAX_STDERR_BYTES`.
    fn read_stderr(&mut self) -> ProcFuture<'_, Vec<u8>>;
    /// Waits for exit and reaps; `true` on exit status 0.
    fn wait(&mut self) -> ProcFuture<'_, io::Result<bool>>;
    /// Kills the process and every process it started.
    fn kill_tree(&mut self);
    /// Writes `bytes` to the stdin held open at spawn, then closes it.
    fn write_stdin(&mut self, bytes: Vec<u8>) -> ProcFuture<'_, io::Result<()>> {
        drop(bytes);
        Box::pin(std::future::ready(Err(io::Error::from(
            io::ErrorKind::Unsupported,
        ))))
    }
}

/// The `claude:haiku` step. Clones share the spare pool; dropping the last
/// clone kills every spare's tree. Writes no files.
#[derive(Clone)]
pub struct ClaudeProvider {
    inner: Arc<Inner>,
}

struct Inner {
    clock: Arc<dyn Clock>,
    program: PathBuf,
    model: String,
    launcher: Arc<dyn Launcher>,
    /// Spares, oldest first.
    idle: Mutex<VecDeque<TreeGuard>>,
}

impl fmt::Debug for ClaudeProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClaudeProvider")
            .field("provider", &PROVIDER_NAME)
            .field("program", &self.inner.program)
            .field("model", &self.inner.model)
            .finish_non_exhaustive()
    }
}

impl ClaudeProvider {
    /// Builds the step from its clock, CLI path, model id and launcher.
    /// Starts nothing.
    pub fn new(
        clock: Arc<dyn Clock>,
        program: PathBuf,
        model: String,
        launcher: Arc<dyn Launcher>,
    ) -> ClaudeProvider {
        ClaudeProvider {
            inner: Arc::new(Inner {
                clock,
                program,
                model,
                launcher,
                idle: Mutex::new(VecDeque::new()),
            }),
        }
    }

    /// Starts spare helpers until [`POOL_SIZE`] are idle, so their start-up
    /// is paid outside any window. Keeps those that started; fails on the
    /// first spawn failure.
    pub async fn warm(&self) -> Result<(), Failure> {
        let inner = &self.inner;
        let start = inner.clock.monotonic();
        while lock(&inner.idle).len() < POOL_SIZE {
            if !inner.spawn_spare() {
                return Err(inner.fail(start, AttemptOutcome::Error, "cli spawn failed"));
            }
        }
        Ok(())
    }

    /// Spare helpers ready for a call.
    pub fn idle(&self) -> usize {
        lock(&self.inner.idle).len()
    }
}

impl Inner {
    async fn run(self: Arc<Inner>, prompt: String, deadline: Mono) -> Result<Reply, Failure> {
        let start = self.clock.monotonic();
        if start >= deadline {
            return Err(self.fail(
                start,
                AttemptOutcome::Timeout,
                "deadline passed before spawn",
            ));
        }
        // The oldest spare has had the longest to start.
        let spare = lock(&self.idle).pop_front();
        let (mut tree, collected) = match spare {
            Some(mut tree) => {
                self.refill();
                let line = user_message(&prompt);
                let sleep = self.clock.sleep_until(deadline);
                let collected = tokio::select! {
                    c = stream(&mut *tree.process, line) => Some(c),
                    () = sleep => None,
                };
                (tree, collected)
            }
            None => {
                let mut args: Vec<String> = [
                    "-p",
                    "--model",
                    self.model.as_str(),
                    "--output-format",
                    "json",
                ]
                .into_iter()
                .map(str::to_owned)
                .collect();
                args.extend(TOOLS_OFF.map(str::to_owned));
                let cmd = CliCommand {
                    program: self.program.clone(),
                    args,
                    stdin: prompt.into_bytes(),
                };
                let Ok(process) = self.launcher.spawn(cmd) else {
                    return Err(self.fail(start, AttemptOutcome::Error, "cli spawn failed"));
                };
                let mut tree = TreeGuard {
                    process,
                    live: true,
                };
                let sleep = self.clock.sleep_until(deadline);
                let collected = tokio::select! {
                    c = collect(&mut *tree.process) => Some(c),
                    () = sleep => None,
                };
                (tree, collected)
            }
        };
        let judged = match collected {
            Some(Collected::Exited { ok, stdout, stderr }) => {
                tree.live = false;
                judge(ok, &stdout, &stderr)
            }
            Some(Collected::Result(line)) => {
                // The helper served its one request.
                tree.kill_and_reap().await;
                judge(true, &line, &[])
            }
            Some(Collected::TooLarge) => {
                tree.kill_and_reap().await;
                Err((AttemptOutcome::Error, "cli output over cap"))
            }
            Some(Collected::Io) => {
                tree.kill_and_reap().await;
                Err((AttemptOutcome::Error, "cli io failed"))
            }
            Some(Collected::Tool) => {
                tree.kill_and_reap().await;
                Err((AttemptOutcome::Error, TOOL_USED))
            }
            Some(Collected::Unexpected) => {
                tree.kill_and_reap().await;
                Err((AttemptOutcome::Error, "cli output is unexpected"))
            }
            None => {
                tree.kill_and_reap().await;
                Err((AttemptOutcome::Timeout, "deadline reached"))
            }
        };
        match judged {
            Ok(json) => Ok(Reply {
                json,
                model: self.model.clone(),
                ms: elapsed_ms(&*self.clock, start),
            }),
            Err((outcome, reason)) => Err(self.fail(start, outcome, reason)),
        }
    }

    /// Starts one spare in the background, outside the caller's deadline.
    fn refill(self: &Arc<Inner>) {
        let weak: Weak<Inner> = Arc::downgrade(self);
        tokio::spawn(async move {
            if let Some(inner) = weak.upgrade() {
                // A failed start leaves the pool short; the next call with
                // no spare runs cold.
                let _ = inner.spawn_spare();
            }
        });
    }

    /// Spawns one helper into the pool, or kills it when the pool is full.
    /// `false` when the spawn failed.
    fn spawn_spare(&self) -> bool {
        let cmd = CliCommand {
            program: self.program.clone(),
            args: helper_args(&self.model),
            stdin: Vec::new(),
        };
        let Ok(process) = self.launcher.spawn(cmd) else {
            return false;
        };
        let tree = TreeGuard {
            process,
            live: true,
        };
        let mut idle = lock(&self.idle);
        if idle.len() < POOL_SIZE {
            idle.push_back(tree);
        }
        true
    }

    fn fail(&self, start: Mono, outcome: AttemptOutcome, reason: &'static str) -> Failure {
        Failure {
            outcome,
            ms: elapsed_ms(&*self.clock, start),
            reason,
        }
    }
}

impl Provider for ClaudeProvider {
    fn name(&self) -> &str {
        PROVIDER_NAME
    }

    fn call(&self, prompt: &str, deadline: Mono) -> ProviderFuture {
        Box::pin(Arc::clone(&self.inner).run(prompt.to_owned(), deadline))
    }
}

/// The `claude:haiku` provider as a chain step, with its prompts.
#[derive(Clone)]
pub struct ClaudeChainStep {
    provider: ClaudeProvider,
    prompts: Arc<dyn PromptSource>,
}

impl ClaudeChainStep {
    /// A step that fills prompts from `prompts` and calls `provider`.
    pub fn new(provider: ClaudeProvider, prompts: Arc<dyn PromptSource>) -> ClaudeChainStep {
        ClaudeChainStep { provider, prompts }
    }
}

impl ChainProvider for ClaudeChainStep {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Cloud
    }

    fn call(&self, req: &ExtractRequest, deadline: Mono) -> CallFuture {
        let Some(filled) = self.prompts.fill(req) else {
            return Box::pin(std::future::ready(Err(CallFailure::Error)));
        };
        let prompt = format!("{}\n\n{}", filled.system, filled.user);
        let call = Provider::call(&self.provider, &prompt, deadline);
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

/// Kills the tree on drop unless the process already exited and was reaped.
struct TreeGuard {
    process: Box<dyn Process>,
    live: bool,
}

impl TreeGuard {
    async fn kill_and_reap(&mut self) {
        self.process.kill_tree();
        // The child was just killed, so its exit status carries nothing.
        let _ = self.process.wait().await;
        self.live = false;
    }
}

impl Drop for TreeGuard {
    fn drop(&mut self) {
        if self.live {
            self.process.kill_tree();
        }
    }
}

enum Collected {
    Exited {
        ok: bool,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    },
    /// A spare's `result` line.
    Result(Vec<u8>),
    TooLarge,
    Io,
    Tool,
    Unexpected,
}

/// Reads stdout to its end under the cap, then stderr, then reaps.
async fn collect(process: &mut dyn Process) -> Collected {
    let mut stdout = Vec::new();
    loop {
        match process.read_stdout().await {
            Ok(Some(chunk)) => {
                if stdout.len() + chunk.len() > MAX_STDOUT_BYTES {
                    return Collected::TooLarge;
                }
                stdout.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(_) => return Collected::Io,
        }
    }
    let stderr = process.read_stderr().await;
    match process.wait().await {
        Ok(ok) => Collected::Exited { ok, stdout, stderr },
        Err(_) => Collected::Io,
    }
}

/// Writes the one user message to a spare and closes its stdin, then reads
/// stdout line by line under the cap up to the `result` line. A tool-use
/// block or an unexpected line ends the read at once. A stream that ends
/// with no `result` line is reaped as in [`collect`].
async fn stream(process: &mut dyn Process, message: Vec<u8>) -> Collected {
    if process.write_stdin(message).await.is_err() {
        return Collected::Io;
    }
    let mut stdout = Vec::new();
    let mut seen = 0;
    loop {
        let chunk = match process.read_stdout().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(_) => return Collected::Io,
        };
        if stdout.len() + chunk.len() > MAX_STDOUT_BYTES {
            return Collected::TooLarge;
        }
        stdout.extend_from_slice(&chunk);
        while let Some(n) = stdout[seen..].iter().position(|b| *b == b'\n') {
            let line = &stdout[seen..seen + n];
            seen += n + 1;
            if let Some(end) = classify(line) {
                return end;
            }
        }
    }
    if let Some(end) = classify(&stdout[seen..]) {
        return end;
    }
    let stderr = process.read_stderr().await;
    match process.wait().await {
        Ok(ok) => Collected::Exited { ok, stdout, stderr },
        Err(_) => Collected::Io,
    }
}

/// `None` for a blank or expected stream-json line; otherwise how the read
/// ends.
fn classify(line: &[u8]) -> Option<Collected> {
    if line.trim_ascii().is_empty() {
        return None;
    }
    let Ok(msg) = serde_json::from_slice::<Value>(line) else {
        return Some(Collected::Unexpected);
    };
    match msg.get("type").and_then(Value::as_str) {
        Some("system" | "rate_limit_event") => None,
        Some("result") => Some(Collected::Result(line.to_vec())),
        Some("assistant") => {
            let blocks = msg
                .pointer("/message/content")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let text = blocks.iter().all(|b| {
                b.get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| TEXT_BLOCKS.contains(&t))
            });
            if text { None } else { Some(Collected::Tool) }
        }
        // A user line in the output is a tool result.
        Some("user") => Some(Collected::Tool),
        _ => Some(Collected::Unexpected),
    }
}

/// One stream-json user message holding `prompt`, newline-terminated.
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

/// The CLI's `result` envelope; other fields are ignored.
#[derive(Deserialize)]
struct Envelope {
    is_error: bool,
    result: Option<Value>,
}

/// Maps a finished run to the JSON object text or a failure (spec Req 8).
fn judge(ok: bool, stdout: &[u8], stderr: &[u8]) -> Result<String, (AttemptOutcome, &'static str)> {
    let limited = is_limit(stdout) || is_limit(stderr);
    let signed_out = has_marker(stdout, LOGIN_MARKERS) || has_marker(stderr, LOGIN_MARKERS);
    if !ok {
        return Err(if limited {
            (AttemptOutcome::Limit, "cli reported a limit")
        } else if signed_out {
            (AttemptOutcome::Error, NOT_SIGNED_IN)
        } else {
            (AttemptOutcome::Error, "cli exited non-zero")
        });
    }
    let Ok(envelope) = serde_json::from_slice::<Envelope>(stdout) else {
        return Err((AttemptOutcome::Invalid, "cli output is not an envelope"));
    };
    if envelope.is_error {
        return Err(if limited {
            (AttemptOutcome::Limit, "cli reported a limit")
        } else if signed_out {
            (AttemptOutcome::Error, NOT_SIGNED_IN)
        } else {
            (AttemptOutcome::Error, "cli reported an error")
        });
    }
    let Some(Value::String(result)) = envelope.result else {
        return Err((AttemptOutcome::Invalid, "envelope has no result text"));
    };
    let Ok(object) = serde_json::from_str::<Map<String, Value>>(unfence(&result)) else {
        return Err((AttemptOutcome::Invalid, "result is not a json object"));
    };
    serde_json::to_string(&object).map_err(|_| (AttemptOutcome::Error, "json encode failed"))
}

fn is_limit(bytes: &[u8]) -> bool {
    has_marker(bytes, LIMIT_MARKERS)
}

fn has_marker(bytes: &[u8], markers: &[&str]) -> bool {
    let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    markers.iter().any(|m| text.contains(m))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Trims `text` and strips one surrounding ```` ``` ```` or ```` ```json ```` fence.
fn unfence(text: &str) -> &str {
    let t = text.trim();
    let Some(body) = t.strip_prefix("```").and_then(|r| r.strip_suffix("```")) else {
        return t;
    };
    body.strip_prefix("json").unwrap_or(body).trim()
}

fn elapsed_ms(clock: &dyn Clock, start: Mono) -> u32 {
    let d = clock
        .monotonic()
        .as_duration()
        .saturating_sub(start.as_duration());
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
}

/// The real launcher: `tokio::process`, its own process group, no shell.
#[derive(Clone, Copy, Debug, Default)]
pub struct CliLauncher;

/// `CREATE_NEW_PROCESS_GROUP` (Win32 process creation flag).
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

impl Launcher for CliLauncher {
    fn spawn(&self, cmd: CliCommand) -> io::Result<Box<dyn Process>> {
        let mut command = tokio::process::Command::new(&cmd.program);
        command
            .args(&cmd.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        #[cfg(windows)]
        command.creation_flags(CREATE_NEW_PROCESS_GROUP);
        let mut child = command.spawn()?;
        let pid = child.id();
        let mut held = child.stdin.take();
        if !cmd.stdin.is_empty()
            && let Some(mut stdin) = held.take()
        {
            let bytes = cmd.stdin;
            // Ends once written, or when the CLI closes or dies.
            tokio::spawn(async move {
                let _ = stdin.write_all(&bytes).await;
            });
        }
        let stderr = child.stderr.take().map(|mut pipe| {
            tokio::spawn(async move {
                let mut kept = Vec::new();
                let mut buf = [0u8; 8192];
                while let Ok(n @ 1..) = pipe.read(&mut buf).await {
                    let room = MAX_STDERR_BYTES.saturating_sub(kept.len());
                    kept.extend_from_slice(&buf[..n.min(room)]);
                }
                kept
            })
        });
        let stdout = child.stdout.take();
        Ok(Box::new(CliProcess {
            child,
            pid,
            stdin: held,
            stdout,
            stderr,
            reaped: false,
        }))
    }
}

struct CliProcess {
    child: tokio::process::Child,
    pid: Option<u32>,
    stdin: Option<tokio::process::ChildStdin>,
    stdout: Option<tokio::process::ChildStdout>,
    stderr: Option<tokio::task::JoinHandle<Vec<u8>>>,
    reaped: bool,
}

impl Process for CliProcess {
    fn read_stdout(&mut self) -> ProcFuture<'_, io::Result<Option<Vec<u8>>>> {
        Box::pin(async move {
            let Some(pipe) = self.stdout.as_mut() else {
                return Ok(None);
            };
            let mut buf = vec![0u8; 64 * 1024];
            let n = pipe.read(&mut buf).await?;
            if n == 0 {
                return Ok(None);
            }
            buf.truncate(n);
            Ok(Some(buf))
        })
    }

    fn read_stderr(&mut self) -> ProcFuture<'_, Vec<u8>> {
        Box::pin(async move {
            match self.stderr.take() {
                Some(task) => task.await.unwrap_or_default(),
                None => Vec::new(),
            }
        })
    }

    fn wait(&mut self) -> ProcFuture<'_, io::Result<bool>> {
        Box::pin(async move {
            let status = self.child.wait().await;
            self.reaped = true;
            status.map(|s| s.success())
        })
    }

    fn kill_tree(&mut self) {
        if self.reaped {
            return;
        }
        if let Some(pid) = self.pid {
            kill_group(pid);
        }
        // The group kill covers the child too; this is the backstop.
        let _ = self.child.start_kill();
    }

    fn write_stdin(&mut self, bytes: Vec<u8>) -> ProcFuture<'_, io::Result<()>> {
        Box::pin(async move {
            let Some(mut pipe) = self.stdin.take() else {
                return Err(io::Error::from(io::ErrorKind::BrokenPipe));
            };
            pipe.write_all(&bytes).await?;
            // Dropping `pipe` closes stdin: the CLI reads one message.
            pipe.flush().await
        })
    }
}

/// Kills process group `pid` (the child was started as its leader).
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
