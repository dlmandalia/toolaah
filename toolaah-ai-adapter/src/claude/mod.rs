#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! U1.77 (M29): the `claude:haiku` provider step, the chain's fallback.
//!
//! Runs the Claude CLI as a subprocess with no shell: fixed arguments, the
//! filled prompt on stdin, the reply read from a 256 KiB capped stdout
//! (04-lld/01-budgets-edge row M29). The call races the injected `Clock`; at
//! the deadline, on oversize output or when the call is dropped, the whole
//! CLI process tree is killed. The CLI finds its own credential in
//! `ai-cli-home` (03-hld-deploy §1); nothing here reads or passes one (NFR-6).
//!
//! `ClaudeChainStep` runs the provider as a `chain::ChainProvider` step; its
//! prompt is the job's filled `system + "\n\n" + user`.

use std::fmt;
use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Map, Value};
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
    /// Bytes written to stdin, which is then closed.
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
}

/// The `claude:haiku` step. Stateless between calls; writes no files.
#[derive(Clone)]
pub struct ClaudeProvider {
    clock: Arc<dyn Clock>,
    program: PathBuf,
    model: String,
    launcher: Arc<dyn Launcher>,
}

impl fmt::Debug for ClaudeProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClaudeProvider")
            .field("provider", &PROVIDER_NAME)
            .field("program", &self.program)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

impl ClaudeProvider {
    /// Builds the step from its clock, CLI path, model id and launcher.
    pub fn new(
        clock: Arc<dyn Clock>,
        program: PathBuf,
        model: String,
        launcher: Arc<dyn Launcher>,
    ) -> ClaudeProvider {
        ClaudeProvider {
            clock,
            program,
            model,
            launcher,
        }
    }

    async fn run(self, stdin: Vec<u8>, deadline: Mono) -> Result<Reply, Failure> {
        let start = self.clock.monotonic();
        let fail = |outcome, reason| Failure {
            outcome,
            ms: elapsed_ms(&*self.clock, start),
            reason,
        };
        if start >= deadline {
            return Err(fail(
                AttemptOutcome::Timeout,
                "deadline passed before spawn",
            ));
        }
        let cmd = CliCommand {
            program: self.program.clone(),
            args: [
                "-p",
                "--model",
                self.model.as_str(),
                "--output-format",
                "json",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            stdin,
        };
        let Ok(process) = self.launcher.spawn(cmd) else {
            return Err(fail(AttemptOutcome::Error, "cli spawn failed"));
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
        let (ok, stdout, stderr) = match collected {
            Some(Collected::Exited { ok, stdout, stderr }) => {
                tree.live = false;
                (ok, stdout, stderr)
            }
            Some(Collected::TooLarge) => {
                tree.kill_and_reap().await;
                return Err(fail(AttemptOutcome::Error, "cli output over cap"));
            }
            Some(Collected::Io) => {
                tree.kill_and_reap().await;
                return Err(fail(AttemptOutcome::Error, "cli io failed"));
            }
            None => {
                tree.kill_and_reap().await;
                return Err(fail(AttemptOutcome::Timeout, "deadline reached"));
            }
        };
        match judge(ok, &stdout, &stderr) {
            Ok(json) => Ok(Reply {
                json,
                model: self.model.clone(),
                ms: elapsed_ms(&*self.clock, start),
            }),
            Err((outcome, reason)) => Err(fail(outcome, reason)),
        }
    }
}

impl Provider for ClaudeProvider {
    fn name(&self) -> &str {
        PROVIDER_NAME
    }

    fn call(&self, prompt: &str, deadline: Mono) -> ProviderFuture {
        Box::pin(self.clone().run(prompt.as_bytes().to_vec(), deadline))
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
    TooLarge,
    Io,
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

/// The CLI's `--output-format json` envelope; other fields are ignored.
#[derive(Deserialize)]
struct Envelope {
    is_error: bool,
    result: Option<Value>,
}

/// Maps a finished run to the JSON object text or a failure (spec Req 8).
fn judge(ok: bool, stdout: &[u8], stderr: &[u8]) -> Result<String, (AttemptOutcome, &'static str)> {
    let limited = is_limit(stdout) || is_limit(stderr);
    if !ok {
        return Err(if limited {
            (AttemptOutcome::Limit, "cli reported a limit")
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
    let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    LIMIT_MARKERS.iter().any(|m| text.contains(m))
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
        if let Some(mut stdin) = child.stdin.take() {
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
            stdout,
            stderr,
            reaped: false,
        }))
    }
}

struct CliProcess {
    child: tokio::process::Child,
    pid: Option<u32>,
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
