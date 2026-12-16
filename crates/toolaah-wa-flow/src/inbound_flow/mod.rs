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
//!   `cancel`. Empty text, any other kind (`qty_cut` included), answers and every `ParseErr` give
//!   no eyes.
//! - Thumbs-up (FR-110): the 👍 only travels inside `ApplyDeal::apply`, which commits it with the
//!   trade write and claim DONE. This module never enqueues a reaction itself.
//! - A non-deal closes the claim with 200 and no reply. A failed apply sends the code's group note
//!   as a reply and closes the claim with the code's HTTP status (`report`); `CLAIM_LEASE_LOST` is
//!   dropped.
//!
//! CR-165: [`InboundFlow::with_qty_cut`] adds two paths through `QtyCutRouter` (M38), each in the
//! same claim task; without it both stay chat.
//!
//! - Cut: a parsed `qty_cut` whose text holds exactly one distinct `T-<digits>` token (any case,
//!   whole token) and a sure qty and MCX. The ref is resolved with [`QtyCutLookup::trade_by_ref`],
//!   the qty is put in the trade's base unit (`g` to `kg` only when exact) and M38 opens the
//!   `settle_prem` ask with the WA sender as X. No ref is chat; two refs, an unsure qty or MCX or a
//!   unit that does not convert is `report(VALIDATION)`; an unknown ref is `report(NOT_FOUND)`.
//!   `Ok` closes with 200 and no reply (M38 queued the question in its own txn).
//! - Answer: any other message with text and a `reply_to_msg_id`. Text that is not a rupee premium
//!   ([`premium_paise`]) is chat with no lookup. Else [`QtyCutLookup::settle_ask_for_reply`] finds
//!   the `settle_prem` ask (none is chat) and M38 confirms it with the paise as decimal text and
//!   the WA sender as the confirmer. M38 marks the claim DONE itself; the flow still tries
//!   `close(200)` (its `Stored` path does not) and ignores a failure. A `VERSION_STALE` that opened
//!   a new ask (`ask_id` set) closes with 200.
//! - On both paths a lookup or M38 `Err` is `report(code)`, and `CLAIM_LEASE_LOST` is dropped.
//!
//! Not implemented yet: the AI fallback, M20 asks and the 45 s holding reply. An unreadable
//! message is treated as chat.
// `Error` is >= 256 bytes by contract (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use toolaah_ports::{
    AskOpen, AskRef, Asks, Claim, Clock, Db, Error, ErrorCode, Idem, InboundAck, Intent, Mono,
    Notify, Outbox, OutboxKind, ParseCtx, SettleService, Source, StoredResult, WaFlow, WaInbound,
    WaParse, WriteCtx,
};
use toolaah_types::{AskId, Qty, TradeId, Version};

use crate::qty_cut::{AskAnswer, InboundAskKind, QtyCutIntent, QtyCutRouter, premium_paise};

/// Tasks in flight per `InboundFlow` (04-lld/01-budgets-edge M24 `JoinSet` cap).
pub const MAX_TASKS: usize = 64;
/// task_deadline = t0 + 57.85 s (04-lld/00-claim-state §1).
pub const TASK_DEADLINE: Duration = Duration::from_millis(57_850);
/// Intent kinds that are deals and earn 👀 (FR-61).
const DEAL_KINDS: [&str; 3] = ["trade", "fix", "cancel"];
/// The parser's qty-cut kind (CR-165).
const QTY_CUT_KIND: &str = "qty_cut";
/// Grams per kg.
const G_PER_KG: i64 = 1_000;

/// Future returned by `ApplyDeal::apply`.
pub type ApplyFuture<'a> = Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'a>>;

/// Future returned by the `QtyCutLookup` reads.
pub type LookupFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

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

/// The trade a cut's `T-<digits>` ref names (CR-165).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutTrade {
    /// Trade id.
    pub id: TradeId,
    /// Its current `version`, the one the cut is made against.
    pub version: Version,
    /// Its commodity's base unit (`kg`).
    pub base_unit: String,
}

/// Seam for the reads the cut and answer paths need (CR-165); core-bin reads Postgres, tests use a
/// fake. Both are reads only.
pub trait QtyCutLookup: Send + Sync {
    /// The trade whose ref is `reference` (as typed, any case); `None` when there is none.
    fn trade_by_ref<'a>(&'a self, reference: &'a str) -> LookupFuture<'a, Option<CutTrade>>;
    /// The `settle_prem` ask a reply to `reply_to_msg_id` in `chat_jid` answers; `None` when the
    /// reply answers no such ask.
    fn settle_ask_for_reply<'a>(
        &'a self,
        chat_jid: &'a str,
        reply_to_msg_id: &'a str,
    ) -> LookupFuture<'a, Option<AskId>>;
}

/// The cut and answer seams `with_qty_cut` sets.
#[derive(Clone)]
struct CutPorts {
    lookup: Arc<dyn QtyCutLookup>,
    settle: Arc<dyn SettleService>,
}

#[derive(Clone)]
struct Ports {
    idem: Arc<dyn Idem>,
    parse: Arc<dyn WaParse>,
    db: Arc<dyn Db>,
    outbox: Arc<dyn Outbox>,
    notify: Arc<dyn Notify>,
    clock: Arc<dyn Clock>,
    apply: Arc<dyn ApplyDeal>,
    cut: Option<CutPorts>,
}

/// The M20 side of the router: only `settle_prem` answers are routed, so every call is 3004.
struct NoAsks;

fn no_asks() -> Error {
    Error::new(ErrorCode::Busy, "M20 asks are not routed from WA")
}

impl Asks for NoAsks {
    fn open<'life0, 'async_trait>(
        &'life0 self,
        _ask: AskOpen,
    ) -> Pin<Box<dyn Future<Output = Result<AskRef, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async { Err(no_asks()) })
    }

    fn answer<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _ctx: &'life1 WriteCtx,
        _id: AskId,
        _answer: String,
    ) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async { Err(no_asks()) })
    }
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
    work: Work,
}

/// What the task does with the message.
enum Work {
    Chat,
    Deal(Intent),
    /// A parsed `qty_cut` and the raw text its ref is read from.
    Cut(Intent, String),
    /// A reply: its text and the replied-to message id.
    Answer(String, String),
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
                cut: None,
            }),
            running: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    /// Turns on the qty-cut and answer paths over `lookup` and M38 `settle` (module doc).
    pub fn with_qty_cut(
        mut self,
        lookup: Arc<dyn QtyCutLookup>,
        settle: Arc<dyn SettleService>,
    ) -> InboundFlow {
        let mut ports = Ports::clone(&self.ports);
        ports.cut = Some(CutPorts { lookup, settle });
        self.ports = Arc::new(ports);
        self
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

        let work = self.classify(&msg);
        let ack = InboundAck::Accepted {
            eyes: matches!(work, Work::Deal(_)),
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
            work,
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

    /// A deal when the code parser reads a deal kind (FR-61); with `with_qty_cut`, a cut for kind
    /// `qty_cut` and an answer for any other reply with text; else chat.
    fn classify(&self, msg: &WaInbound) -> Work {
        let Some(text) = msg.text.as_deref().filter(|t| !t.is_empty()) else {
            return Work::Chat;
        };
        let mut ctx = ParseCtx::default();
        ctx.chat_jid.clone_from(&msg.chat_jid);
        ctx.sender.clone_from(&msg.sender);
        ctx.reply_to_msg_id.clone_from(&msg.reply_to_msg_id);
        ctx.edited = msg.edited;
        let intent = self.ports.parse.parse(text, &ctx).ok();
        let kind = intent.as_ref().and_then(|i| i.kind.clone());
        match (intent, kind.as_deref()) {
            (Some(intent), Some(k)) if DEAL_KINDS.contains(&k) => return Work::Deal(intent),
            _ if self.ports.cut.is_none() => return Work::Chat,
            (Some(intent), Some(QTY_CUT_KIND)) => return Work::Cut(intent, text.to_owned()),
            _ => {}
        }
        match &msg.reply_to_msg_id {
            Some(reply_to) => Work::Answer(text.to_owned(), reply_to.clone()),
            None => Work::Chat,
        }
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
    let intent = match (&task.work, &ports.cut) {
        (Work::Deal(intent), _) => intent.clone(),
        (Work::Cut(intent, text), Some(cut)) => {
            return run_cut(ports, cut, task, intent, text).await;
        }
        (Work::Answer(text, reply_to), Some(cut)) => {
            return run_answer(ports, cut, task, text, reply_to).await;
        }
        _ => {
            let _ = close(ports, task, 200, None).await;
            return;
        }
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

/// The cut path (module doc): resolve the one ref, convert the qty, open the ask through M38.
async fn run_cut(ports: &Ports, cut: &CutPorts, task: &Task, intent: &Intent, text: &str) {
    let refs = trade_refs(text);
    let Some(reference) = refs.first() else {
        let _ = close(ports, task, 200, None).await;
        return;
    };
    let unsure = |f: &str| intent.unsure_fields.iter().any(|u| u == f);
    let sure = refs.len() == 1 && !unsure("qty") && !unsure("mcx");
    let (Some(qty), Some(unit), Some(mcx), true) =
        (intent.qty, intent.unit.as_deref(), intent.mcx, sure)
    else {
        let _ = report(ports, task, ErrorCode::Validation).await;
        return;
    };
    let trade = match cut.lookup.trade_by_ref(reference).await {
        Ok(Some(trade)) => trade,
        Ok(None) => {
            let _ = report(ports, task, ErrorCode::NotFound).await;
            return;
        }
        Err(e) => {
            let _ = report(ports, task, e.code).await;
            return;
        }
    };
    let Some(qty) = in_base_unit(qty, unit, &trade.base_unit) else {
        let _ = report(ports, task, ErrorCode::Validation).await;
        return;
    };
    let body = QtyCutIntent {
        trade: trade.id,
        version: trade.version,
        qty,
        sqoff_mcx: mcx,
        cut_msg_id: Some(task.msg_id.clone()),
        sender: task.sender.clone(),
        chat_jid: task.chat_jid.clone(),
    };
    match QtyCutRouter::new(&NoAsks, cut.settle.as_ref())
        .qty_cut(&body)
        .await
    {
        Ok(_) => {
            let _ = close(ports, task, 200, None).await;
        }
        Err(e) if e.code == ErrorCode::ClaimLeaseLost => {}
        Err(e) => {
            let _ = report(ports, task, e.code).await;
        }
    }
}

/// The answer path (module doc): a rupee premium replying to an open `settle_prem` ask goes to the
/// M38 confirm; anything else is chat.
async fn run_answer(ports: &Ports, cut: &CutPorts, task: &Task, text: &str, reply_to: &str) {
    let Some(paise) = premium_paise(text) else {
        let _ = close(ports, task, 200, None).await;
        return;
    };
    let ask = match cut
        .lookup
        .settle_ask_for_reply(&task.chat_jid, reply_to)
        .await
    {
        Ok(Some(ask)) => ask,
        Ok(None) => {
            let _ = close(ports, task, 200, None).await;
            return;
        }
        Err(e) => {
            let _ = report(ports, task, e.code).await;
            return;
        }
    };
    let answer = AskAnswer {
        ask,
        kind: InboundAskKind::SettlePrem,
        answer: paise.to_string(),
        sender: task.sender.clone(),
        msg_id: task.msg_id.clone(),
    };
    match QtyCutRouter::new(&NoAsks, cut.settle.as_ref())
        .answer(&answer)
        .await
    {
        // M38 marked the claim DONE unless it replayed a stored settle; this close covers that
        // case and finds no IN_PROGRESS claim otherwise, which rolls back.
        Ok(_) => {
            let _ = close(ports, task, 200, None).await;
        }
        Err(e) if e.code == ErrorCode::ClaimLeaseLost => {}
        Err(e) if e.code == ErrorCode::VersionStale && e.ask_id.is_some() => {
            let _ = close(ports, task, 200, None).await;
        }
        Err(e) => {
            let _ = report(ports, task, e.code).await;
        }
    }
}

/// The distinct `T-<digits>` tokens of `text`, upper-cased, in order. A token is a run of ASCII
/// letters, digits and `-`.
fn trade_refs(text: &str) -> Vec<String> {
    let mut refs: Vec<String> = Vec::new();
    for token in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
        let is_ref = token
            .strip_prefix(['T', 't'])
            .and_then(|r| r.strip_prefix('-'))
            .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
        let token = token.to_ascii_uppercase();
        if is_ref && !refs.contains(&token) {
            refs.push(token);
        }
    }
    refs
}

/// `qty` in `unit` as the trade's `base`: the same unit as it is, `g` to `kg` only when exact.
fn in_base_unit(qty: Qty, unit: &str, base: &str) -> Option<Qty> {
    if unit == base {
        return Some(qty);
    }
    match (unit, base) {
        ("g", "kg") if qty.e4() % G_PER_KG == 0 => Some(Qty::from_e4(qty.e4() / G_PER_KG)),
        _ => None,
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
