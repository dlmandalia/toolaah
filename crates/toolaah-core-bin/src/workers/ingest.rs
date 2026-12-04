//! ORDER: 80
//! Worker `ingest`: supervises the warm M28 ingest child (04-lld/02-w2-core-bin §2 `ingest`, §4
//! "ingest: warm child request"; A29; m6).
//!
//! - **Trigger.** An M28 request: [`Supervisor::doc_extract`].
//! - **DB class.** None.
//! - **Concurrency.** One warm child; requests are served one at a time.
//! - **Contract.** The child is `<current exe> --ingest` by default ([`ChildCommand::current_exe`]);
//!   the command is a constructor parameter so tests can run a stub. A request with no answer
//!   within [`KILL_AFTER`] on `Clock` kills the child, a new one is spawned at once and the request
//!   falls back to `AiAdapter::extract` (A29). A child that exits or crashes is respawned at once
//!   (a child that keeps exiting before serving anything backs off 1 s doubling to 30 s), and a
//!   request in flight falls back the same way.
//! - **Framing.** M28 owns the stdin/stdout framing (`serve_stdio()`, A29). The supervisor talks
//!   through the injected [`ChildCodec`] seam and defines no framing of its own (approved
//!   04-12 13:45 IST). M28's codec plugs in once `serve_stdio()` lands; until then the registered
//!   [`spawn`] idles (evidence/U2.02/defects.md).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::sync::{Mutex, oneshot, watch};
use tokio::task::JoinHandle;
use toolaah_clock::Clock;
use toolaah_ports::{AiAdapter, DocExtract, Error, ErrorCode, ExtractRequest, ExtractResponse};

use super::outbox::{idle, pause, restart_delay};
use crate::state::{AppState, Shutdown};

/// A request with no answer by then kills the child (04-lld/02-w2-core-bin §2 `ingest`).
pub const KILL_AFTER: Duration = Duration::from_secs(3);

/// The child's stdin/stdout framing; M28 owns the real one (`serve_stdio()`).
pub trait ChildCodec: Send + Sync {
    /// One request frame for `file`.
    fn encode(&self, file: &[u8]) -> Vec<u8>;
    /// Takes one complete answer off the front of `buf`; `None` until a whole frame is there.
    fn decode(&self, buf: &mut Vec<u8>) -> Option<Result<DocExtract, Error>>;
}

/// Program and arguments of the ingest child.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildCommand {
    program: PathBuf,
    args: Vec<String>,
}

impl ChildCommand {
    /// `program` with `args`.
    pub fn new(
        program: impl Into<PathBuf>,
        args: impl IntoIterator<Item = String>,
    ) -> ChildCommand {
        ChildCommand {
            program: program.into(),
            args: args.into_iter().collect(),
        }
    }

    /// The production child: this executable with `--ingest`.
    pub fn current_exe() -> Result<ChildCommand, Error> {
        let exe = std::env::current_exe()
            .map_err(|e| Error::new(ErrorCode::Internal, format!("current exe: {e}")))?;
        Ok(ChildCommand::new(exe, ["--ingest".to_owned()]))
    }
}

/// Who answered a request.
#[derive(Debug)]
pub enum Extracted {
    /// The warm child, parsed by the codec.
    Child(DocExtract),
    /// The AI fallback (A29).
    Ai(ExtractResponse),
}

/// One running child.
struct Live {
    generation: u64,
    stdin: ChildStdin,
    stdout: ChildStdout,
    buf: Vec<u8>,
    kill: Option<oneshot::Sender<()>>,
    exited: watch::Receiver<bool>,
    served: bool,
}

impl Live {
    fn exited(&self) -> bool {
        *self.exited.borrow()
    }

    fn kill(&mut self) {
        if let Some(k) = self.kill.take() {
            let _ = k.send(());
        }
    }
}

/// Why the child did not answer.
enum Miss {
    /// No answer within [`KILL_AFTER`].
    Timeout,
    /// The child exited or its pipes broke.
    Gone(String),
    /// The child answered something the codec rejected.
    Bad(Box<Error>),
}

/// The warm-child supervisor.
pub struct Supervisor {
    cmd: ChildCommand,
    codec: Arc<dyn ChildCodec>,
    clock: Arc<dyn Clock>,
    ai: Arc<dyn AiAdapter>,
    live: Mutex<Option<Live>>,
    generation: AtomicU64,
    spawns: AtomicU32,
    kills: AtomicU32,
    fallbacks: AtomicU32,
    in_flight: AtomicBool,
}

impl Supervisor {
    /// A supervisor running `cmd`, framing with `codec`, timing on `clock`, falling back to `ai`.
    pub fn new(
        cmd: ChildCommand,
        codec: Arc<dyn ChildCodec>,
        clock: Arc<dyn Clock>,
        ai: Arc<dyn AiAdapter>,
    ) -> Supervisor {
        Supervisor {
            cmd,
            codec,
            clock,
            ai,
            live: Mutex::new(None),
            generation: AtomicU64::new(0),
            spawns: AtomicU32::new(0),
            kills: AtomicU32::new(0),
            fallbacks: AtomicU32::new(0),
            in_flight: AtomicBool::new(false),
        }
    }

    /// Children spawned so far.
    pub fn spawns(&self) -> u32 {
        self.spawns.load(Ordering::SeqCst)
    }

    /// Children killed for missing [`KILL_AFTER`].
    pub fn kills(&self) -> u32 {
        self.kills.load(Ordering::SeqCst)
    }

    /// Requests served by the AI fallback.
    pub fn fallbacks(&self) -> u32 {
        self.fallbacks.load(Ordering::SeqCst)
    }

    /// A request is waiting on the child.
    pub fn in_flight(&self) -> bool {
        self.in_flight.load(Ordering::SeqCst)
    }

    fn spawn_child(&self) -> Result<Live, Error> {
        let fail = |e: &dyn std::fmt::Display| {
            Error::new(ErrorCode::Internal, format!("ingest child spawn: {e}"))
        };
        let mut child = Command::new(&self.cmd.program)
            .args(&self.cmd.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| fail(&e))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(fail(&"no stdin/stdout pipe"));
        };
        let (kill_tx, kill_rx) = oneshot::channel::<()>();
        let (exit_tx, exited) = watch::channel(false);
        tokio::spawn(async move {
            tokio::select! {
                _ = child.wait() => {}
                // A kill request, or the `Live` dropped.
                _ = kill_rx => {
                    let _ = child.kill().await;
                }
            }
            let _ = exit_tx.send(true);
        });
        self.spawns.fetch_add(1, Ordering::SeqCst);
        Ok(Live {
            generation: self.generation.fetch_add(1, Ordering::SeqCst) + 1,
            stdin,
            stdout,
            buf: Vec::new(),
            kill: Some(kill_tx),
            exited,
            served: false,
        })
    }

    /// Reads `file` through the warm child; on a miss, through the AI adapter with `ai_req`.
    pub async fn doc_extract(
        &self,
        file: &[u8],
        ai_req: ExtractRequest,
    ) -> Result<Extracted, Error> {
        let miss = {
            let mut slot = self.live.lock().await;
            match self.ask_child(&mut slot, file).await {
                Ok(doc) => return Ok(Extracted::Child(doc)),
                Err(miss) => miss,
            }
        };
        let why = match miss {
            Miss::Timeout => format!("no answer within {} s; child killed", KILL_AFTER.as_secs()),
            Miss::Gone(e) => format!("child gone: {e}"),
            Miss::Bad(e) => format!("bad answer: {e}"),
        };
        eprintln!("toolaah-core-bin: ingest: {why}; falling back to AI");
        self.fallbacks.fetch_add(1, Ordering::SeqCst);
        Ok(Extracted::Ai(self.ai.extract(ai_req).await?))
    }

    async fn ask_child(&self, slot: &mut Option<Live>, file: &[u8]) -> Result<DocExtract, Miss> {
        if slot.as_ref().is_none_or(Live::exited) {
            *slot = Some(self.spawn_child().map_err(|e| Miss::Bad(Box::new(e)))?);
        }
        let Some(live) = slot.as_mut() else {
            return Err(Miss::Gone("no child".to_owned()));
        };
        let frame = self.codec.encode(file);
        let now = self.clock.monotonic();
        let deadline = now.checked_add(KILL_AFTER).unwrap_or(now);
        self.in_flight.store(true, Ordering::SeqCst);
        let got = tokio::select! {
            r = exchange(live, &frame, &*self.codec) => r,
            () = self.clock.sleep_until(deadline) => Err(Miss::Timeout),
        };
        self.in_flight.store(false, Ordering::SeqCst);
        match got {
            Ok(doc) => {
                live.served = true;
                Ok(doc)
            }
            Err(Miss::Bad(e)) => Err(Miss::Bad(e)),
            Err(miss) => {
                if matches!(miss, Miss::Timeout) {
                    live.kill();
                    self.kills.fetch_add(1, Ordering::SeqCst);
                }
                // Respawn at once; a failed spawn is retried on the next request or by `run`.
                *slot = self.spawn_child().ok();
                Err(miss)
            }
        }
    }

    /// Keeps a warm child until shutdown: spawns one, respawns it when it exits, kills it on
    /// shutdown.
    pub fn run(self: Arc<Self>, sd: Shutdown) -> JoinHandle<()> {
        tokio::spawn(async move {
            let mut crashes = 0u32;
            loop {
                let watched = tokio::select! {
                    slot = self.live.lock() => self.ensure(slot),
                    () = sd.wait() => None,
                };
                let Some((generation, mut exited)) = watched else {
                    if sd.is_set() {
                        break;
                    }
                    crashes = crashes.saturating_add(1);
                    if !pause(&*self.clock, &sd, restart_delay(crashes)).await {
                        break;
                    }
                    continue;
                };
                tokio::select! {
                    _ = exited.wait_for(|e| *e) => {}
                    () = sd.wait() => break,
                }
                let served = {
                    let mut slot = self.live.lock().await;
                    match slot.as_ref() {
                        Some(l) if l.generation == generation => {
                            let served = l.served;
                            *slot = None;
                            Some(served)
                        }
                        // Replaced by a request that respawned it.
                        _ => None,
                    }
                };
                match served {
                    Some(true) => crashes = 0,
                    Some(false) => {
                        crashes = crashes.saturating_add(1);
                        eprintln!("toolaah-core-bin: ingest: child exited; respawning");
                        if crashes > 1
                            && !pause(&*self.clock, &sd, restart_delay(crashes - 1)).await
                        {
                            break;
                        }
                    }
                    None => {}
                }
            }
            if let Some(mut l) = self.live.lock().await.take() {
                l.kill();
            }
        })
    }

    /// A live child in `slot` (spawned if needed): its generation and exit signal.
    fn ensure(
        &self,
        mut slot: tokio::sync::MutexGuard<'_, Option<Live>>,
    ) -> Option<(u64, watch::Receiver<bool>)> {
        if slot.as_ref().is_none_or(Live::exited) {
            match self.spawn_child() {
                Ok(l) => *slot = Some(l),
                Err(e) => {
                    eprintln!("toolaah-core-bin: ingest: {e}");
                    return None;
                }
            }
        }
        slot.as_ref().map(|l| (l.generation, l.exited.clone()))
    }
}

/// Writes `frame` and reads until the codec yields one answer.
async fn exchange(
    live: &mut Live,
    frame: &[u8],
    codec: &dyn ChildCodec,
) -> Result<DocExtract, Miss> {
    let gone = |e: std::io::Error| Miss::Gone(e.to_string());
    live.stdin.write_all(frame).await.map_err(gone)?;
    live.stdin.flush().await.map_err(gone)?;
    loop {
        if let Some(answer) = codec.decode(&mut live.buf) {
            return answer.map_err(|e| Miss::Bad(Box::new(e)));
        }
        if live.stdout.read_buf(&mut live.buf).await.map_err(gone)? == 0 {
            return Err(Miss::Gone("child closed stdout".to_owned()));
        }
    }
}

/// The registered worker. M28's `serve_stdio()` framing is not on this base, so no child runs.
pub fn spawn(_s: &AppState, sd: Shutdown) -> JoinHandle<()> {
    idle(
        sd,
        "ingest",
        "M28 serve_stdio() framing is not on this base; no warm child (A29)",
    )
}
