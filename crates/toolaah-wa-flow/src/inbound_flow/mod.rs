//! U1.57 `inbound_flow`: the `WaFlow` port for `POST /wa/inbound` (03-hld-modules §2 M24; 04-lld/01-budgets-edge M24).
//!
//! `InboundFlow::inbound` checks the deadline, claims the message (`Idem::claim`), and answers 202
//! with `eyes` or replays the stored result. It then runs one background task per claim.
//!
//! - At most 64 tasks run at once per `InboundFlow`; a 65th distinct message gets `BUSY` and no claim.
//!   A second `inbound` for a message whose task is still running starts no second task.
//! - Each task is cancelled at t0 + 57.85 s (04-lld/00-claim-state §1): the work is dropped with no
//!   write, and the sweeper (M03) recovers the claim after the lease.
//! - Eyes (FR-61): `eyes` is true only when the code parser reads the text as kind `trade`, `fix` or
//!   `cancel`. Empty text, any other kind and every `ParseErr` give no eyes.
//! - Thumbs-up (FR-110): the 👍 only travels inside `ApplyDeal::apply`, which commits it with the
//!   trade write and claim DONE. This module never enqueues a reaction itself.
//! - A non-deal closes the claim with 200 and no reply. A failed apply sends the code's group note
//!   as a reply and closes the claim with the code's HTTP status; `CLAIM_LEASE_LOST` is dropped.
//!
//! Not implemented yet: the AI fallback, asks and the 45 s holding reply. An unreadable message is
//! treated as chat.
// `Error` is >= 256 bytes by contract (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use toolaah_ports::{
    Claim, Clock, Db, Error, ErrorCode, Idem, InboundAck, Intent, Mono, Notify, Outbox, OutboxKind,
    ParseCtx, Source, StoredResult, WaFlow, WaInbound, WaParse, WriteCtx,
};

/// Tasks in flight per `InboundFlow` (04-lld/01-budgets-edge M24 `JoinSet` cap).
pub const MAX_TASKS: usize = 64;
/// task_deadline = t0 + 57.85 s (04-lld/00-claim-state §1).
pub const TASK_DEADLINE: Duration = Duration::from_millis(57_850);
/// Intent kinds that are deals and earn 👀 (FR-61).
const DEAL_KINDS: [&str; 3] = ["trade", "fix", "cancel"];

/// Future returned by `ApplyDeal::apply`.
pub type ApplyFuture<'a> = Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'a>>;

/// The 👍 reaction an applied deal records in its own write txn (FR-110; sql/0012 `outbox`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    /// Always `OutboxKind::WaReact`.
    pub kind: OutboxKind,
    /// Group the deal came from.
    pub chat_jid: String,
    /// The deal message the reaction targets.
    pub msg_id: String,
    /// Always `👍`.
    pub emoji: &'static str,
}

impl Reaction {
    fn thumbs_up(chat_jid: &str, msg_id: &str) -> Reaction {
        Reaction {
            kind: OutboxKind::WaReact,
            chat_jid: chat_jid.to_owned(),
            msg_id: msg_id.to_owned(),
            emoji: "👍",
        }
    }

    /// Outbox payload `{chat_jid, reply_to, emoji}` (schemas/wa_outbox.schema.json item).
    pub fn payload(&self) -> String {
        outbox_payload(&self.chat_jid, &self.msg_id, "emoji", self.emoji)
    }
}

/// Seam for the deal write: trade write, the 👍 `react` and claim DONE (`key`, `attempt_id`) in one
/// transaction; `Err` means nothing was committed (04-lld/00-walkthrough step 5).
///
/// The real implementation is the W2 wiring (U2.08) or a port CR that lets `TradeService` join the
/// claim's transaction; tests use a fake.
pub trait ApplyDeal: Send + Sync {
    /// Applies one deal and records `react` in the same transaction.
    fn apply<'a>(
        &'a self,
        intent: Intent,
        ctx: WriteCtx,
        key: &'a str,
        attempt_id: i32,
        react: Reaction,
    ) -> ApplyFuture<'a>;
}

struct Ports {
    idem: Arc<dyn Idem>,
    parse: Arc<dyn WaParse>,
    db: Arc<dyn Db>,
    outbox: Arc<dyn Outbox>,
    notify: Arc<dyn Notify>,
    clock: Arc<dyn Clock>,
    apply: Arc<dyn ApplyDeal>,
}

type Running = Arc<Mutex<HashSet<String>>>;

fn lock(running: &Running) -> MutexGuard<'_, HashSet<String>> {
    running.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One reserved task slot; dropping it frees the slot and the `msg_id` entry.
struct Slot {
    running: Running,
    msg_id: String,
}

impl Drop for Slot {
    fn drop(&mut self) {
        lock(&self.running).remove(&self.msg_id);
    }
}

/// Fixed task state: everything the background task needs, owned.
struct Task {
    msg_id: String,
    chat_jid: String,
    sender: String,
    attempt_id: i32,
    deadline: Mono,
    /// The parsed deal, or `None` for chat.
    deal: Option<Intent>,
}

/// M24 `WaFlow` implementation (03-hld-modules §2 M24).
pub struct InboundFlow {
    ports: Arc<Ports>,
    running: Running,
}

impl InboundFlow {
    /// Builds the flow from its ports and the deal-write seam.
    pub fn new(
        idem: Arc<dyn Idem>,
        parse: Arc<dyn WaParse>,
        db: Arc<dyn Db>,
        outbox: Arc<dyn Outbox>,
        notify: Arc<dyn Notify>,
        clock: Arc<dyn Clock>,
        apply: Arc<dyn ApplyDeal>,
    ) -> InboundFlow {
        InboundFlow {
            ports: Arc::new(Ports {
                idem,
                parse,
                db,
                outbox,
                notify,
                clock,
                apply,
            }),
            running: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    async fn handle(
        &self,
        msg: WaInbound,
        elapsed_ms: u32,
        budget_ms: u32,
    ) -> Result<InboundAck, Error> {
        if elapsed_ms >= budget_ms {
            return Err(Error::new(ErrorCode::Deadline, "inbound budget spent"));
        }
        let now = self.ports.clock.monotonic().as_duration();
        let t0 = Mono::from_duration(now.saturating_sub(Duration::from_millis(elapsed_ms.into())));

        // Reserve a slot before claiming; `None` means this message's task is already running.
        let slot = {
            let mut running = lock(&self.running);
            if running.contains(&msg.msg_id) {
                None
            } else if running.len() >= MAX_TASKS {
                return Err(Error::new(ErrorCode::Busy, "inbound tasks full"));
            } else {
                running.insert(msg.msg_id.clone());
                Some(Slot {
                    running: Arc::clone(&self.running),
                    msg_id: msg.msg_id.clone(),
                })
            }
        };

        let attempt_id = match self.ports.idem.claim(&msg.msg_id, t0).await? {
            Claim::Done(stored) => return Ok(InboundAck::Replay(stored)),
            Claim::InProgress { attempt_id, .. } => attempt_id,
            _ => return Err(Error::new(ErrorCode::Internal, "unknown claim state")),
        };

        let deal = self.parse_deal(&msg);
        let ack = InboundAck::Accepted {
            eyes: deal.is_some(),
        };
        let Some(slot) = slot else {
            return Ok(ack);
        };
        let Some(deadline) = t0.checked_add(TASK_DEADLINE) else {
            return Ok(ack);
        };
        let task = Task {
            msg_id: msg.msg_id,
            chat_jid: msg.chat_jid,
            sender: msg.sender,
            attempt_id,
            deadline,
            deal,
        };
        let ports = Arc::clone(&self.ports);
        tokio::spawn(async move {
            let _slot = slot;
            let expired = ports.clock.sleep_until(task.deadline);
            tokio::select! {
                biased;
                () = expired => {}
                () = run(&ports, &task) => {}
            }
        });
        Ok(ack)
    }

    /// The deal intent when the code parser reads a deal kind, else `None` (FR-61).
    fn parse_deal(&self, msg: &WaInbound) -> Option<Intent> {
        let text = msg.text.as_deref().filter(|t| !t.is_empty())?;
        let mut ctx = ParseCtx::default();
        ctx.chat_jid.clone_from(&msg.chat_jid);
        ctx.sender.clone_from(&msg.sender);
        ctx.reply_to_msg_id.clone_from(&msg.reply_to_msg_id);
        ctx.edited = msg.edited;
        let intent = self.ports.parse.parse(text, &ctx).ok()?;
        let is_deal = intent
            .kind
            .as_deref()
            .is_some_and(|k| DEAL_KINDS.contains(&k));
        is_deal.then_some(intent)
    }
}

impl WaFlow for InboundFlow {
    fn inbound<'life0, 'async_trait>(
        &'life0 self,
        msg: WaInbound,
        elapsed_ms: u32,
        budget_ms: u32,
    ) -> Pin<Box<dyn Future<Output = Result<InboundAck, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.handle(msg, elapsed_ms, budget_ms))
    }
}

/// The task body; failures write nothing and leave the claim to the sweeper.
async fn run(ports: &Ports, task: &Task) {
    let Some(intent) = task.deal.clone() else {
        let _ = close(ports, task, 200, None).await;
        return;
    };
    let mut ctx = WriteCtx::new(Source::Wa, task.sender.as_str());
    ctx.msg_id = Some(task.msg_id.clone());
    let react = Reaction::thumbs_up(&task.chat_jid, &task.msg_id);
    let applied = ports
        .apply
        .apply(intent, ctx, &task.msg_id, task.attempt_id, react)
        .await;
    match applied {
        Ok(()) => {}
        Err(e) if e.code == ErrorCode::ClaimLeaseLost => {}
        Err(e) => {
            let _ = report(ports, task, e.code).await;
        }
    }
}

/// Sends the code's group note as a reply, then closes the claim with the code's HTTP status.
async fn report(ports: &Ports, task: &Task, code: ErrorCode) -> Result<(), Error> {
    let note = ports.notify.group_note(code)?;
    let reply = outbox_payload(&task.chat_jid, &task.msg_id, "text", &note);
    close(ports, task, http_status(code), Some(reply)).await
}

/// One txn: the optional reply, then claim DONE, then COMMIT. Any error drops the txn (rollback).
async fn close(
    ports: &Ports,
    task: &Task,
    status: u16,
    reply: Option<String>,
) -> Result<(), Error> {
    let mut tx = ports.db.tx().await?;
    if let Some(payload) = reply {
        ports
            .outbox
            .enqueue(&mut tx, OutboxKind::WaReply, payload)
            .await?;
    }
    let mut result = StoredResult::default();
    result.http_status = Some(status);
    ports
        .idem
        .finish(&mut tx, &task.msg_id, task.attempt_id, result)
        .await?;
    tx.commit().await
}

/// HTTP status of a code (contracts/errors.toml `http`), 422 when it has none.
fn http_status(code: ErrorCode) -> u16 {
    match code {
        ErrorCode::NotFound => 404,
        ErrorCode::PayloadTooLarge => 413,
        ErrorCode::Unauthorized => 401,
        ErrorCode::PreconditionRequired => 428,
        ErrorCode::VersionStale
        | ErrorCode::DuplicateHeld
        | ErrorCode::BarAllocated
        | ErrorCode::ReleasedLocked
        | ErrorCode::SeriesConflict
        | ErrorCode::ClaimLeaseLost => 409,
        ErrorCode::QuorumLost | ErrorCode::Busy | ErrorCode::RetryExhausted | ErrorCode::Held => {
            503
        }
        ErrorCode::Deadline => 504,
        ErrorCode::Internal => 500,
        _ => 422,
    }
}

/// WA outbox payload `{chat_jid, reply_to, <field>}` as JSON text (schemas/wa_outbox.schema.json item).
fn outbox_payload(chat_jid: &str, reply_to: &str, field: &str, value: &str) -> String {
    let mut out = String::with_capacity(64 + chat_jid.len() + reply_to.len() + value.len());
    out.push_str("{\"chat_jid\":");
    push_json_str(&mut out, chat_jid);
    out.push_str(",\"reply_to\":");
    push_json_str(&mut out, reply_to);
    out.push(',');
    push_json_str(&mut out, field);
    out.push(':');
    push_json_str(&mut out, value);
    out.push('}');
    out
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}
