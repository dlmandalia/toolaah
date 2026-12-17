//! U1.57 `inbound_flow`: the `WaFlow` port for `POST /wa/inbound` (03-hld-modules §2 M24; 04-lld/01-budgets-edge M24).
//!
//! `InboundFlow::inbound` checks the deadline, claims the message (`Idem::claim`), and answers 202
//! with `eyes` or replays the stored result. It then runs one background task per claim.
//!
//! - At most 64 tasks run at once per `InboundFlow`; a 65th distinct message gets `BUSY` and no claim.
//!   A second `inbound` for a message whose task is still running starts no second task.
//! - Each task is cancelled at t0 + 57.85 s (04-lld/00-claim-state §1): the work is dropped with no
//!   write, and the sweeper (M03) recovers the claim after the lease.
//! - Eyes (FR-61): `eyes` is true when the code parser reads the text as kind `trade`, `fix` or
//!   `cancel`, and (CR-176, with `with_asks`) for a top-up and a bare number: FR-61 lists only the
//!   deal kinds, but the golden `expect` asks for 👀 on those two paths too. Empty text, any other
//!   kind (`qty_cut` included), answers and every other `ParseErr` give no eyes.
//! - Thumbs-up (FR-110): the 👍 only travels inside `ApplyDeal::apply`, which commits it with the
//!   trade write and claim DONE. The only reaction this module enqueues itself is the AI path's 👀.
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
//! CR-175: [`InboundFlow::with_ai`] adds the AI fallback over the `AiAdapter` port (M29) and a
//! [`WaIntentCodec`]; without it an unreadable message stays chat.
//!
//! - Eligible: non-empty text, no `media_ref`, not edited, `WaParse::parse` gave
//!   `ParseErr::Unknown`, and the message is not on the answer path (with `with_qty_cut`, any reply
//!   with text stays an answer). Parsed kinds, `Ambiguous` and `WrongGroup` never reach the AI.
//! - The 202 has no eyes. In the claim task the codec builds the request (`Ok(None)` or `Err` is
//!   chat, close 200) with the claim key, the `attempt_id`, the cloud window up to t0 + 5.85 s and
//!   the local step `min(12 s, task_deadline - now - 2.15 s)`; then exactly one `extract`, with no
//!   DB txn held. The task deadline cancels it with no write, as on every path.
//! - A deal answer (`trade`, `fix`, `cancel`) first commits a 👀 `WaReact` in its own short txn (a
//!   failure is ignored), then goes through `ApplyDeal::apply` as a code-path deal. Any other answer
//!   is chat.
//! - An `extract` `Err` is `report(code)` (`CLAIM_LEASE_LOST` dropped); an `exhausted` status is
//!   `report(AI_EXHAUSTED)`; an answer with no `json` is `report(VALIDATION)`; a codec `intent` `Err`
//!   is `report(code)`. None of them writes a trade.
//!
//! CR-176: [`InboundFlow::with_asks`] adds the real M20 `Asks` and an [`AskLookup`]; without it a
//! top-up and a bare number stay chat (no eyes) and an `AMBIGUOUS` apply closes 200 with no reply.
//!
//! - Top-up: parsed kind `top_up` (`N more`, `Total N`), reply or not, is a deal with eyes. It goes
//!   through `ApplyDeal::apply` like a deal; it comes before the answer path.
//! - Bare number: `ParseErr::Ambiguous` on a message that is not a reply (FR-108). Nothing is
//!   applied; the ask step opens one `ambiguous` ask and asks e.g. `Q-001 MCX or net?`. An
//!   `Ambiguous` reply keeps the answer path (settle_prem premiums are bare numbers).
//! - Ask step: also run when `apply` returns `AMBIGUOUS` for a `top_up` or `fix`. [`AskLookup`]
//!   finds an ask whose `claim_key` is the message id (a redelivery after a crash between `open`
//!   and the close) and reuses it; else `Asks::open` runs once (own txn) with kind `Ambiguous`,
//!   `claim_key` the message id and a JSON payload naming the reason (and the readings or the
//!   candidate trade ids, cut to the 4 KB ask limit). Then `close(200)` commits the question reply
//!   (it starts with the `q_no`, never echoes member text) and the claim DONE in one txn. A lookup
//!   or `open` `Err` is `report(code)`, `CLAIM_LEASE_LOST` dropped. `QtyCutRouter` keeps `NoAsks`.
//!
//! Not implemented yet: the ask answer path (a reply to an M20 ask writes nothing: with
//! `with_qty_cut` it is chat, never the AI) and the 45 s holding reply.
// `Error` is >= 256 bytes by contract (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use toolaah_ports::{
    AiAdapter, AskKind, AskOpen, AskRef, Asks, Claim, Clock, Db, Error, ErrorCode, ExtractRequest,
    ExtractStatus, Idem, InboundAck, Intent, Mono, Notify, Outbox, OutboxKind, ParseCtx, ParseErr,
    SettleService, Source, StoredResult, WaFlow, WaInbound, WaParse, WriteCtx,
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
/// The parser's `N more` / `Total N` kind (CR-176).
const TOP_UP_KIND: &str = "top_up";
/// The parser's MCX fix kind; with `top_up`, an `AMBIGUOUS` apply of it opens an ask (CR-176).
const FIX_KIND: &str = "fix";
/// Largest ask payload in bytes (04-lld/01-budgets-core M20: payload <= 4 KB).
const MAX_ASK_PAYLOAD: usize = 4096;
/// Grams per kg.
const G_PER_KG: i64 = 1_000;
/// The cloud window ends at t0 + 5.85 s (03-hld-wa-path §1 #3).
const CLOUD_WINDOW_END: Duration = Duration::from_millis(5_850);
/// The local step's cap (03-hld-wa-path §1).
const LOCAL_CAP: Duration = Duration::from_millis(12_000);
/// Kept back from the task deadline for the local step (03-hld-wa-path §1).
const LOCAL_RESERVE: Duration = Duration::from_millis(2_150);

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

    /// The 👀 the AI path queues once its answer is a deal (FR-61).
    fn eyes(chat_jid: &str, msg_id: &str) -> Reaction {
        Reaction {
            kind: OutboxKind::WaReact,
            chat_jid: chat_jid.to_owned(),
            msg_id: msg_id.to_owned(),
            emoji: "👀",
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

/// Seam for the `wa_intent` JSON (CR-175): builds the extract request and maps the answer, so
/// this crate needs no JSON dependency. core-bin reads Settings; tests use a fake.
pub trait WaIntentCodec: Send + Sync {
    /// The request for `text` from `chat_jid`; `Ok(None)` means the message is not eligible and
    /// no call is made.
    fn request(
        &self,
        chat_jid: &str,
        text: &str,
        claim_key: &str,
        attempt_id: i32,
        cloud_window_ms: u32,
        local_deadline_ms: u32,
    ) -> Result<Option<ExtractRequest>, Error>;
    /// The intent in the answer's `json`; `Ok(None)` is a non-deal answer, `Err` an invalid one.
    fn intent(&self, json: &str) -> Result<Option<Intent>, Error>;
}

/// Seam for the M20 read the ask step needs (CR-176); core-bin reads Postgres, tests use a fake.
pub trait AskLookup: Send + Sync {
    /// The ask whose `claim_key` is `claim_key`; `None` when there is none. Read only.
    fn ask_for_claim<'a>(&'a self, claim_key: &'a str) -> LookupFuture<'a, Option<AskRef>>;
}

/// The M20 seams `with_asks` sets.
#[derive(Clone)]
struct AskPorts {
    asks: Arc<dyn Asks>,
    lookup: Arc<dyn AskLookup>,
}

/// The AI seams `with_ai` sets.
#[derive(Clone)]
struct AiPorts {
    adapter: Arc<dyn AiAdapter>,
    codec: Arc<dyn WaIntentCodec>,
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
    ai: Option<AiPorts>,
    ask: Option<AskPorts>,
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
    t0: Mono,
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
    /// Unreadable text for the AI and the replied-to message id, if any (CR-175).
    Ai(String, Option<String>),
    /// A parsed `top_up` (CR-176).
    TopUp(Intent),
    /// A bare number and its two readings (CR-176).
    Bare(&'static str, &'static str),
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
                ai: None,
                ask: None,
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

    /// Turns on the AI fallback over `ai` and `codec` (module doc).
    pub fn with_ai(mut self, ai: Arc<dyn AiAdapter>, codec: Arc<dyn WaIntentCodec>) -> InboundFlow {
        let mut ports = Ports::clone(&self.ports);
        ports.ai = Some(AiPorts { adapter: ai, codec });
        self.ports = Arc::new(ports);
        self
    }

    /// Turns on the top-up and bare-number paths and the ask step over M20 `asks` and `lookup`
    /// (module doc).
    pub fn with_asks(mut self, asks: Arc<dyn Asks>, lookup: Arc<dyn AskLookup>) -> InboundFlow {
        let mut ports = Ports::clone(&self.ports);
        ports.ask = Some(AskPorts { asks, lookup });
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
            eyes: matches!(work, Work::Deal(_) | Work::TopUp(_) | Work::Bare(..)),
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
            t0,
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

    /// A deal when the code parser reads a deal kind (FR-61); with `with_asks`, a top-up for kind
    /// `top_up` and a bare number for `Ambiguous` with no reply; with `with_qty_cut`, a cut for kind
    /// `qty_cut` and an answer for any other reply with text; with `with_ai`, the AI for eligible
    /// `ParseErr::Unknown` text; else chat.
    fn classify(&self, msg: &WaInbound) -> Work {
        let Some(text) = msg.text.as_deref().filter(|t| !t.is_empty()) else {
            return Work::Chat;
        };
        let mut ctx = ParseCtx::default();
        ctx.chat_jid.clone_from(&msg.chat_jid);
        ctx.sender.clone_from(&msg.sender);
        ctx.reply_to_msg_id.clone_from(&msg.reply_to_msg_id);
        ctx.edited = msg.edited;
        let parsed = self.ports.parse.parse(text, &ctx);
        let unknown = parsed == Err(ParseErr::Unknown);
        let asks = self.ports.ask.is_some();
        if let (Err(ParseErr::Ambiguous(a, b)), true, None) = (&parsed, asks, &msg.reply_to_msg_id)
        {
            return Work::Bare(a, b);
        }
        let intent = parsed.ok();
        let kind = intent.as_ref().and_then(|i| i.kind.clone());
        match (intent, kind.as_deref(), &self.ports.cut) {
            (Some(intent), Some(k), _) if DEAL_KINDS.contains(&k) => return Work::Deal(intent),
            (Some(intent), Some(TOP_UP_KIND), _) if asks => return Work::TopUp(intent),
            (Some(intent), Some(QTY_CUT_KIND), Some(_)) => {
                return Work::Cut(intent, text.to_owned());
            }
            (_, _, Some(_)) if msg.reply_to_msg_id.is_some() => {
                let reply_to = msg.reply_to_msg_id.clone().unwrap_or_default();
                return Work::Answer(text.to_owned(), reply_to);
            }
            _ => {}
        }
        if unknown && self.ports.ai.is_some() && msg.media_ref.is_none() && !msg.edited {
            return Work::Ai(text.to_owned(), msg.reply_to_msg_id.clone());
        }
        Work::Chat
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
        (Work::Deal(intent) | Work::TopUp(intent), _) => intent.clone(),
        (Work::Bare(a, b), _) => {
            if let Some(asks) = &ports.ask {
                ask(ports, asks, task, &Question::Bare(a, b)).await;
            } else {
                let _ = close(ports, task, 200, None).await;
            }
            return;
        }
        (Work::Cut(intent, text), Some(cut)) => {
            return run_cut(ports, cut, task, intent, text).await;
        }
        (Work::Answer(text, reply_to), Some(cut)) => {
            return run_answer(ports, cut, task, text, reply_to).await;
        }
        (Work::Ai(text, reply_to), _) => match &ports.ai {
            Some(ai) => return run_ai(ports, ai, task, text, reply_to.as_deref()).await,
            None => {
                let _ = close(ports, task, 200, None).await;
                return;
            }
        },
        _ => {
            let _ = close(ports, task, 200, None).await;
            return;
        }
    };
    apply_deal(ports, task, intent).await;
}

/// A deal through `ApplyDeal::apply` with the 👍; `Ok` and a lost lease need nothing more. An
/// `AMBIGUOUS` `top_up` or `fix` goes to the ask step (close 200 with no reply without
/// `with_asks`); any other `Err` is `report(code)`.
async fn apply_deal(ports: &Ports, task: &Task, intent: Intent) {
    let kind = intent.kind.clone();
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
        Err(e) if e.code == ErrorCode::Ambiguous => {
            let question = match kind.as_deref() {
                Some(TOP_UP_KIND) => Question::TopUp,
                Some(FIX_KIND) => {
                    let ids = e
                        .fields
                        .iter()
                        .filter(|f| f.path.starts_with("candidates["))
                        .map(|f| f.rule.to_string())
                        .collect();
                    Question::Fix(ids)
                }
                _ => {
                    let _ = report(ports, task, e.code).await;
                    return;
                }
            };
            match &ports.ask {
                Some(asks) => ask(ports, asks, task, &question).await,
                None => {
                    let _ = close(ports, task, 200, None).await;
                }
            }
        }
        Err(e) => {
            let _ = report(ports, task, e.code).await;
        }
    }
}

/// What an ask asks (CR-176).
enum Question {
    /// A bare number and its two readings (FR-108).
    Bare(&'static str, &'static str),
    /// A top-up with no single quoted target.
    TopUp,
    /// A fix whose trade is unclear; the candidate trade ids, oldest first.
    Fix(Vec<String>),
}

impl Question {
    /// The `ask.payload` JSON: the reason and the readings or candidates, within 4 KB.
    fn payload(&self) -> String {
        let mut out = String::from("{\"reason\":");
        match self {
            Question::Bare(a, b) => {
                push_json_str(&mut out, "bare_number");
                out.push_str(",\"readings\":[");
                push_json_str(&mut out, a);
                out.push(',');
                push_json_str(&mut out, b);
                out.push(']');
            }
            Question::TopUp => push_json_str(&mut out, "top_up_target"),
            Question::Fix(ids) => {
                push_json_str(&mut out, "fix_target");
                out.push_str(",\"candidates\":[");
                let mut first = true;
                for id in ids {
                    let mut item = String::new();
                    if !first {
                        item.push(',');
                    }
                    push_json_str(&mut item, id);
                    // Room for the closing `]}`.
                    if out.len() + item.len() + 2 > MAX_ASK_PAYLOAD {
                        break;
                    }
                    out.push_str(&item);
                    first = false;
                }
                out.push(']');
            }
        }
        out.push('}');
        out
    }

    /// The group question: the `q_no`, then fixed text (never member text).
    fn text(&self, q_no: &str) -> String {
        match self {
            Question::Bare(a, b) => format!("{q_no} {} or {}?", reading(a), reading(b)),
            Question::TopUp => {
                format!("{q_no} Which booking is this for? Please reply to that booking.")
            }
            Question::Fix(_) => {
                format!("{q_no} Which booking is this MCX fix for? Please reply to that booking.")
            }
        }
    }
}

/// A parser reading word as the group sees it: `mcx` is `MCX`.
fn reading(word: &str) -> &str {
    if word.eq_ignore_ascii_case("mcx") {
        "MCX"
    } else {
        word
    }
}

/// The ask step (module doc): reuse the message's ask or open one, then close 200 with the
/// question.
async fn ask(ports: &Ports, asks: &AskPorts, task: &Task, question: &Question) {
    let found = match asks.lookup.ask_for_claim(&task.msg_id).await {
        Ok(found) => found,
        Err(e) if e.code == ErrorCode::ClaimLeaseLost => return,
        Err(e) => {
            let _ = report(ports, task, e.code).await;
            return;
        }
    };
    let opened = match found {
        Some(opened) => opened,
        None => {
            let mut open = AskOpen::new(AskKind::Ambiguous, &task.chat_jid, question.payload());
            open.claim_key = Some(task.msg_id.clone());
            match asks.asks.open(open).await {
                Ok(opened) => opened,
                Err(e) if e.code == ErrorCode::ClaimLeaseLost => return,
                Err(e) => {
                    let _ = report(ports, task, e.code).await;
                    return;
                }
            }
        }
    };
    let text = question.text(&opened.q_no);
    let reply = outbox_payload(&task.chat_jid, &task.msg_id, "text", &text);
    let _ = close(ports, task, 200, Some(reply)).await;
}

/// The AI path (module doc): one `extract` with no txn held, then the deal (after a 👀) or chat.
async fn run_ai(ports: &Ports, ai: &AiPorts, task: &Task, text: &str, reply_to: Option<&str>) {
    let now = ports.clock.monotonic().as_duration();
    let elapsed = now.saturating_sub(task.t0.as_duration());
    let cloud = CLOUD_WINDOW_END.saturating_sub(elapsed);
    let local = task
        .deadline
        .as_duration()
        .saturating_sub(now)
        .saturating_sub(LOCAL_RESERVE)
        .min(LOCAL_CAP);
    let request = ai.codec.request(
        &task.chat_jid,
        text,
        &task.msg_id,
        task.attempt_id,
        whole_ms(cloud),
        whole_ms(local),
    );
    let Ok(Some(request)) = request else {
        let _ = close(ports, task, 200, None).await;
        return;
    };
    let answer = match ai.adapter.extract(request).await {
        Ok(answer) => answer,
        Err(e) if e.code == ErrorCode::ClaimLeaseLost => return,
        Err(e) => {
            let _ = report(ports, task, e.code).await;
            return;
        }
    };
    if answer.status != ExtractStatus::Ok {
        let _ = report(ports, task, ErrorCode::AiExhausted).await;
        return;
    }
    let Some(json) = answer.json else {
        let _ = report(ports, task, ErrorCode::Validation).await;
        return;
    };
    let mut intent = match ai.codec.intent(&json) {
        Ok(Some(intent)) if is_deal(&intent) => intent,
        Ok(_) => {
            let _ = close(ports, task, 200, None).await;
            return;
        }
        Err(e) => {
            let _ = report(ports, task, e.code).await;
            return;
        }
    };
    intent.reply_to_msg_id = reply_to.map(str::to_owned);
    // The 👀 is best effort: a failed txn rolls back and the deal still goes ahead.
    let _ = react(ports, &Reaction::eyes(&task.chat_jid, &task.msg_id)).await;
    apply_deal(ports, task, intent).await;
}

/// True for a deal kind (FR-61).
fn is_deal(intent: &Intent) -> bool {
    intent
        .kind
        .as_deref()
        .is_some_and(|k| DEAL_KINDS.contains(&k))
}

/// `d` in whole ms, saturating at `u32::MAX`.
fn whole_ms(d: Duration) -> u32 {
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
}

/// One txn: enqueue `reaction`, then COMMIT.
async fn react(ports: &Ports, reaction: &Reaction) -> Result<(), Error> {
    let mut tx = ports.db.tx().await?;
    ports
        .outbox
        .enqueue(&mut tx, reaction.kind, reaction.payload())
        .await?;
    tx.commit().await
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
