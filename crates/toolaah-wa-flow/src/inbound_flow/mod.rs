//! U1.57 `inbound_flow`: the `WaFlow` port for `POST /wa/inbound` (03-hld-modules §2 M24; 04-lld/01-budgets-edge M24).
//!
//! `InboundFlow::inbound` checks the deadline, claims the message (`Idem::claim`), and answers 202
//! with `eyes` or replays the stored result. It then runs one background task per claim.
//!
//! - At most 64 tasks run at once per [`TaskLimit`]; a 65th distinct message gets `BUSY` and no
//!   claim. core-bin shares one limit with its `ReportFlow` through [`InboundFlow::with_task_limit`].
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
//! CR-188: with `with_asks`, a deal whose `apply` returns [`Applied::AwaitingPremium`] (a `trade`
//! booking, code or AI read, saved INCOMPLETE with MCX and no premium; FR-68) gets the premium ask
//! step after the apply commit. [`AskLookup`] finding an ask for the message id ends it; else
//! `Asks::open` runs once with kind `Ambiguous` (the contract `AskKind` has no premium kind, and a
//! `settle_prem` ask would be read by M38 as a qty cut), `claim_key` the message id and payload
//! `{"reason":"premium","trade_id":<id>,"trade_ref":"<ref>"}`. Its `AskRef` gets one `wa_reply`
//! `<q_no> Premium for <party>, <quantity>?` (e.g. `Q-010 Premium for Chintamani, 7 peti?`), enqueued
//! in its own short txn. The claim is already DONE, so the step never closes, reports or finishes
//! it; a lookup, `open` or enqueue `Err` is logged to stderr (CR-196: step, message id, trade id,
//! error) and dropped (no note, no retry, the trade stays). The ask has
//! no side effect: a reply to the question takes the answer path unchanged, finds no `settle_prem`
//! ask and is chat. Without `with_asks`, awaiting premium is the same as done.
//!
//! CR-177: [`InboundFlow::with_files`] adds the WA file path (FR-63) over the M28 `Ingest`, a
//! [`MediaStore`], a [`StockWeights`] lookup, a [`PathBSave`] seam and a [`FileCodec`]; the AI is
//! the adapter `with_ai` set.
//!
//! - Any message with a `media_ref` (an empty one too) is a file, classified before any text
//!   parsing: a caption is never read as a deal, ask, answer or AI text, and the 202 has no eyes.
//!   Text messages classify as before.
//! - Without `with_files`, or when `media_ref` is not 64 lowercase hex (the bridge's `unavailable`
//!   marker too), or the asset is missing or not `COMPLETE`, the task is `report(VALIDATION)`. Core
//!   never fetches a path or URL.
//! - The type comes from the leading bytes: `PK\x03\x04` Excel, `%PDF-` PDF, `FF D8 FF` (JPEG) or
//!   `89 50 4E 47` (PNG) photo; anything else is `report(VALIDATION)`.
//! - Reader: `Ingest::allot_extract` (Excel) or `doc_extract` (PDF) on `spawn_blocking`; a photo
//!   has no M28 reader. `Layout` or `Timeout`, and every photo, go to one AI `extract` (job
//!   `allot_extract` or `doc_extract`, input `{"media_ref":"<sha256>"}`, the claim key and
//!   attempt id, the `run_ai` cloud window and local step). `Corrupt` is `report(VALIDATION)`,
//!   `TooLarge` `report(PAYLOAD_TOO_LARGE)`; no AI (no `with_ai` or no codec request) is
//!   `report(VALIDATION)`; an `extract` `Err` is `report(code)`, `exhausted` is
//!   `report(AI_EXHAUSTED)` and an answer with no or invalid `json` is `report(VALIDATION)`.
//! - Excel (FR-112..114): [`PathBSave::save`] with `WriteCtx` `wa`, the sender and the msg id.
//!   `Ok` commits a 👍 in its own short txn (a failure is ignored) and closes 200; an `Err` with
//!   fields replies the code's group note then one line per field `rule` (the Path B wording) and
//!   closes with the code's status; any other `Err` is `report(code)`. Path B is the only business
//!   write; its txn and `allocation_bar_live_uq` keep one winner per bar (NFR-16).
//! - PDF or photo (FR-63, FR-15): no bars or any `unsure_fields` is `report(VALIDATION)`. Each bar
//!   whose `bar_no` matches exactly one received bar must be within that commodity's
//!   `weight_tolerance`; bars not in stock or matching several are not checked. A failure replies
//!   the `WEIGHT_TOLERANCE` note then `bar <bar_no>: weight is outside the commodity tolerance` per
//!   bar and closes 422; a pass closes 200 with `File read: <label>, <n> bars. Checks passed.`
//!   (`packing list`, `invoice` or `document`; doc_type is never echoed). Nothing is written.
//! - Every failure writes no business record, and `CLAIM_LEASE_LOST` is dropped.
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

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use toolaah_ports::{
    AiAdapter, AllotExtract, AskKind, AskOpen, AskRef, Asks, Claim, Clock, Db, DocExtract, Error,
    ErrorCode, ExtractRequest, ExtractStatus, Idem, InboundAck, Ingest, IngestErr, Intent, Mono,
    Notify, Outbox, OutboxKind, ParseCtx, ParseErr, Plan, SettleService, Source, StoredResult,
    WaFlow, WaInbound, WaParse, WriteCtx,
};
use toolaah_types::{AskId, Qty, TradeId, Version};

use crate::qty_cut::{AskAnswer, InboundAskKind, QtyCutIntent, QtyCutRouter, premium_paise};

/// Tasks in flight per [`TaskLimit`] (04-lld/01-budgets-edge M24 task cap), shared with core-bin's
/// `ReportFlow` when it wires [`InboundFlow::with_task_limit`].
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

/// Leading bytes of an xlsx (zip) file (CR-177).
const XLSX_MAGIC: &[u8] = b"PK\x03\x04";
/// Leading bytes of a PDF (CR-177).
const PDF_MAGIC: &[u8] = b"%PDF-";
/// Leading bytes of a JPEG (CR-177).
const JPEG_MAGIC: &[u8] = &[0xFF, 0xD8, 0xFF];
/// Leading bytes of a PNG (CR-177).
const PNG_MAGIC: &[u8] = &[0x89, 0x50, 0x4E, 0x47];

/// Future returned by `ApplyDeal::apply`.
pub type ApplyFuture<'a> = Pin<Box<dyn Future<Output = Result<Applied, Error>> + Send + 'a>>;

/// What a committed `ApplyDeal::apply` wrote (CR-188).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applied {
    /// Committed; nothing more to do.
    Done,
    /// Committed: a `trade` booking saved INCOMPLETE with MCX and no premium (FR-68).
    AwaitingPremium(AwaitingPremium),
}

/// The booking a premium ask names (CR-188).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AwaitingPremium {
    /// The created trade.
    pub trade_id: TradeId,
    /// Its `ref`.
    pub trade_ref: String,
    /// Its counterparty's `display_name`.
    pub party: String,
    /// The booked quantity as the group sees it, e.g. `7 peti` or `3 kg`.
    pub quantity: String,
}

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
/// transaction; `Ok` says what was committed, `Err` means nothing was (04-lld/00-walkthrough
/// step 5).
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

/// Seam for the stored WA media (CR-177): the bytes of the asset whose sha256 is `sha256`, chunks
/// joined in order; `None` when it is missing or not `COMPLETE`. Read only.
pub trait MediaStore: Send + Sync {
    /// The `COMPLETE` asset's bytes, or `None`.
    fn complete_bytes<'a>(&'a self, sha256: [u8; 32]) -> LookupFuture<'a, Option<Vec<u8>>>;
}

/// One received bar for the FR-15 weight check (CR-177).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StockWeight {
    /// `bar.weight` at 1e-4 of the base unit.
    pub weight: Qty,
    /// Its commodity's `weight_tolerance`.
    pub tolerance: Qty,
}

/// Seam for the stock read the weight check needs (CR-177); read only.
pub trait StockWeights: Send + Sync {
    /// Every received bar with exactly this `bar_no`.
    fn bars<'a>(&'a self, bar_no: &'a str) -> LookupFuture<'a, Vec<StockWeight>>;
}

/// Seam for the Path B save of a read allotment sheet (CR-177; FR-112..114): checks every bar and
/// saves all of them pinned, or nothing (`VALIDATION` with one field per failure).
pub trait PathBSave: Send + Sync {
    /// Runs Path B on `extract` for `ctx`.
    fn save<'a>(&'a self, ctx: WriteCtx, extract: AllotExtract) -> LookupFuture<'a, Plan>;
}

/// The AI job a file goes to (CR-177).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileJob {
    /// `doc_extract` (job B): a PDF or photo.
    Doc,
    /// `allot_extract` (job C): an allotment sheet.
    Allot,
}

/// Seam for the file jobs' JSON (CR-177), so this crate needs no JSON dependency. core-bin reads
/// Settings; tests use a fake.
pub trait FileCodec: Send + Sync {
    /// The request for `job` on the file `media_ref`; `None` means no AI call can be made.
    fn request(
        &self,
        job: FileJob,
        media_ref: &str,
        claim_key: &str,
        attempt_id: i32,
        cloud_window_ms: u32,
        local_deadline_ms: u32,
    ) -> Option<ExtractRequest>;
    /// A `doc_extract` answer, strictly against schemas/doc_extract.schema.json.
    fn doc(&self, json: &str) -> Result<DocExtract, Error>;
    /// An `allot_extract` answer, strictly against schemas/allot_extract.schema.json.
    fn allot(&self, json: &str) -> Result<AllotExtract, Error>;
}

/// The file seams `with_files` sets.
#[derive(Clone)]
struct FilePorts {
    ingest: Arc<dyn Ingest>,
    media: Arc<dyn MediaStore>,
    stock: Arc<dyn StockWeights>,
    path_b: Arc<dyn PathBSave>,
    codec: Arc<dyn FileCodec>,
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
    files: Option<FilePorts>,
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

/// [`MAX_TASKS`] task slots; clones share the same slots (#967). A reserve never waits.
#[derive(Clone)]
pub struct TaskLimit {
    slots: Arc<Semaphore>,
}

impl TaskLimit {
    /// A limit of [`MAX_TASKS`] free slots.
    pub fn new() -> TaskLimit {
        TaskLimit {
            slots: Arc::new(Semaphore::new(MAX_TASKS)),
        }
    }

    /// One slot, or `None` at once when all [`MAX_TASKS`] are held.
    pub fn try_reserve(&self) -> Option<TaskPermit> {
        let permit = Arc::clone(&self.slots).try_acquire_owned().ok()?;
        Some(TaskPermit { _permit: permit })
    }
}

impl Default for TaskLimit {
    fn default() -> TaskLimit {
        TaskLimit::new()
    }
}

/// One held [`TaskLimit`] slot; dropping it gives the slot back.
pub struct TaskPermit {
    _permit: OwnedSemaphorePermit,
}

/// One reserved task slot; dropping it frees the `msg_id` entry and the permit.
struct Slot {
    running: Running,
    msg_id: String,
    _permit: TaskPermit,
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
    /// A file message and its `media_ref` (CR-177).
    File(String),
}

/// M24 `WaFlow` implementation (03-hld-modules §2 M24).
pub struct InboundFlow {
    ports: Arc<Ports>,
    running: Running,
    limit: TaskLimit,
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
                files: None,
            }),
            running: Arc::new(Mutex::new(HashSet::new())),
            limit: TaskLimit::new(),
        }
    }

    /// Counts this flow's tasks against `limit` instead of its own (core-bin shares it with
    /// `ReportFlow`; module doc).
    pub fn with_task_limit(mut self, limit: TaskLimit) -> InboundFlow {
        self.limit = limit;
        self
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

    /// Turns on the file path over the M28 `ingest`, the `media` store, the `stock` weights, the
    /// Path B `path_b` seam and `codec` (module doc).
    pub fn with_files(
        mut self,
        ingest: Arc<dyn Ingest>,
        media: Arc<dyn MediaStore>,
        stock: Arc<dyn StockWeights>,
        path_b: Arc<dyn PathBSave>,
        codec: Arc<dyn FileCodec>,
    ) -> InboundFlow {
        let mut ports = Ports::clone(&self.ports);
        ports.files = Some(FilePorts {
            ingest,
            media,
            stock,
            path_b,
            codec,
        });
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
            } else if let Some(permit) = self.limit.try_reserve() {
                running.insert(msg.msg_id.clone());
                Some(Slot {
                    running: Arc::clone(&self.running),
                    msg_id: msg.msg_id.clone(),
                    _permit: permit,
                })
            } else {
                return Err(Error::new(ErrorCode::Busy, "inbound tasks full"));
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
    /// `ParseErr::Unknown` text; else chat. Any message with a `media_ref` is a file (CR-177).
    fn classify(&self, msg: &WaInbound) -> Work {
        if let Some(media_ref) = &msg.media_ref {
            return Work::File(media_ref.clone());
        }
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
        (Work::File(media_ref), _) => return run_file(ports, task, media_ref).await,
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

/// A deal through `ApplyDeal::apply` with the 👍; `Done` and a lost lease need nothing more,
/// `AwaitingPremium` goes to the premium ask step with `with_asks` (CR-188). An `AMBIGUOUS`
/// `top_up` or `fix` goes to the ask step (close 200 with no reply without `with_asks`); any other
/// `Err` is `report(code)`.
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
        Ok(Applied::Done) => {}
        Ok(Applied::AwaitingPremium(booking)) => {
            if let Some(asks) = &ports.ask {
                premium_ask(ports, asks, task, &booking).await;
            }
        }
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

/// The premium ask step (module doc, CR-188): after the apply commit, reuse the message's ask or
/// open one and queue its question in its own txn; every `Err` is logged (step, message id, trade
/// id, error) and dropped, and the claim is never touched.
async fn premium_ask(ports: &Ports, asks: &AskPorts, task: &Task, booking: &AwaitingPremium) {
    match asks.lookup.ask_for_claim(&task.msg_id).await {
        Ok(None) => {}
        Ok(Some(_)) => return,
        Err(e) => {
            eprintln!(
                "toolaah-wa-flow: premium ask: lookup failed: msg_id={} trade_id={}: {e}",
                task.msg_id,
                booking.trade_id.get()
            );
            return;
        }
    }
    let mut open = AskOpen::new(AskKind::Ambiguous, &task.chat_jid, premium_payload(booking));
    open.claim_key = Some(task.msg_id.clone());
    let opened = match asks.asks.open(open).await {
        Ok(opened) => opened,
        Err(e) => {
            eprintln!(
                "toolaah-wa-flow: premium ask: open failed: msg_id={} trade_id={}: {e}",
                task.msg_id,
                booking.trade_id.get()
            );
            return;
        }
    };
    let text = format!(
        "{} Premium for {}, {}?",
        opened.q_no, booking.party, booking.quantity
    );
    let reply = outbox_payload(&task.chat_jid, &task.msg_id, "text", &text);
    if let Err(e) = enqueue(ports, OutboxKind::WaReply, reply).await {
        eprintln!(
            "toolaah-wa-flow: premium ask: enqueue failed: msg_id={} trade_id={}: {e}",
            task.msg_id,
            booking.trade_id.get()
        );
    }
}

/// The premium ask's `ask.payload`: `{"reason":"premium","trade_id":<id>,"trade_ref":"<ref>"}`.
fn premium_payload(booking: &AwaitingPremium) -> String {
    let mut out = String::from("{\"reason\":");
    push_json_str(&mut out, "premium");
    out.push_str(&format!(
        ",\"trade_id\":{},\"trade_ref\":",
        booking.trade_id.get()
    ));
    push_json_str(&mut out, &booking.trade_ref);
    out.push('}');
    out
}

/// The AI path (module doc): one `extract` with no txn held, then the deal (after a 👀) or chat.
async fn run_ai(ports: &Ports, ai: &AiPorts, task: &Task, text: &str, reply_to: Option<&str>) {
    let (cloud, local) = ai_windows(ports, task);
    let request = ai
        .codec
        .request(&task.chat_jid, text, &task.msg_id, task.attempt_id, cloud, local);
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

/// The cloud window up to t0 + 5.85 s and the local step `min(12 s, deadline - now - 2.15 s)`, in
/// whole ms.
fn ai_windows(ports: &Ports, task: &Task) -> (u32, u32) {
    let now = ports.clock.monotonic().as_duration();
    let elapsed = now.saturating_sub(task.t0.as_duration());
    let cloud = CLOUD_WINDOW_END.saturating_sub(elapsed);
    let local = task
        .deadline
        .as_duration()
        .saturating_sub(now)
        .saturating_sub(LOCAL_RESERVE)
        .min(LOCAL_CAP);
    (whole_ms(cloud), whole_ms(local))
}

/// What a file is, by its leading bytes (CR-177).
#[derive(Clone, Copy)]
enum FileKind {
    Excel,
    Pdf,
    Photo,
}

impl FileKind {
    fn of(bytes: &[u8]) -> Option<FileKind> {
        if bytes.starts_with(XLSX_MAGIC) {
            Some(FileKind::Excel)
        } else if bytes.starts_with(PDF_MAGIC) {
            Some(FileKind::Pdf)
        } else if bytes.starts_with(JPEG_MAGIC) || bytes.starts_with(PNG_MAGIC) {
            Some(FileKind::Photo)
        } else {
            None
        }
    }
}

/// The 32 bytes of a 64-char lowercase hex sha256; `None` for anything else.
fn sha256_bytes(hex: &str) -> Option<[u8; 32]> {
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let raw = hex.as_bytes();
    if raw.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    let (pairs, _) = raw.as_chunks::<2>();
    for (byte, [hi, lo]) in out.iter_mut().zip(pairs) {
        *byte = (digit(*hi)? << 4) | digit(*lo)?;
    }
    Some(out)
}

/// Why a file step stopped: a code to report, or nothing (a lost lease is dropped).
type Stop = Option<ErrorCode>;

/// `Err(e)` as a [`Stop`]: `CLAIM_LEASE_LOST` is dropped, anything else is its code.
fn stop(e: &Error) -> Stop {
    (e.code != ErrorCode::ClaimLeaseLost).then_some(e.code)
}

/// The file path (module doc): load, type, read, then the Excel or PDF/photo step.
async fn run_file(ports: &Ports, task: &Task, media_ref: &str) {
    let result = match &ports.files {
        Some(files) => file_task(ports, files, task, media_ref).await,
        None => Err(Some(ErrorCode::Validation)),
    };
    if let Err(Some(code)) = result {
        let _ = report(ports, task, code).await;
    }
}

async fn file_task(
    ports: &Ports,
    files: &FilePorts,
    task: &Task,
    media_ref: &str,
) -> Result<(), Stop> {
    let sha = sha256_bytes(media_ref).ok_or(Some(ErrorCode::Validation))?;
    let bytes = files
        .media
        .complete_bytes(sha)
        .await
        .map_err(|e| stop(&e))?
        .ok_or(Some(ErrorCode::Validation))?;
    let kind = FileKind::of(&bytes).ok_or(Some(ErrorCode::Validation))?;
    match kind {
        FileKind::Excel => {
            let ingest = Arc::clone(&files.ingest);
            let read = tokio::task::spawn_blocking(move || ingest.allot_extract(&bytes)).await;
            let extract = match m28(read)? {
                Some(extract) => extract,
                None => {
                    let json = file_ai(ports, files, task, FileJob::Allot, media_ref).await?;
                    files
                        .codec
                        .allot(&json)
                        .map_err(|_| Some(ErrorCode::Validation))?
                }
            };
            save_sheet(ports, files, task, extract).await
        }
        FileKind::Pdf | FileKind::Photo => {
            let read = match kind {
                FileKind::Pdf => {
                    let ingest = Arc::clone(&files.ingest);
                    m28(tokio::task::spawn_blocking(move || ingest.doc_extract(&bytes)).await)?
                }
                _ => None,
            };
            let doc = match read {
                Some(doc) => doc,
                None => {
                    let json = file_ai(ports, files, task, FileJob::Doc, media_ref).await?;
                    files
                        .codec
                        .doc(&json)
                        .map_err(|_| Some(ErrorCode::Validation))?
                }
            };
            check_doc(ports, files, task, doc).await
        }
    }
}

/// An M28 read: `Some` on success, `None` for the AI fallback (`Layout`, `Timeout`), else the code.
fn m28<T>(read: Result<Result<T, IngestErr>, tokio::task::JoinError>) -> Result<Option<T>, Stop> {
    match read {
        Ok(Ok(value)) => Ok(Some(value)),
        Ok(Err(IngestErr::Layout | IngestErr::Timeout)) => Ok(None),
        Ok(Err(IngestErr::TooLarge)) => Err(Some(ErrorCode::PayloadTooLarge)),
        Ok(Err(IngestErr::Corrupt)) => Err(Some(ErrorCode::Validation)),
        Err(_) => Err(Some(ErrorCode::Internal)),
    }
}

/// One AI `extract` for `job` on the file; the answer's `json` (module doc).
async fn file_ai(
    ports: &Ports,
    files: &FilePorts,
    task: &Task,
    job: FileJob,
    media_ref: &str,
) -> Result<String, Stop> {
    let ai = ports.ai.as_ref().ok_or(Some(ErrorCode::Validation))?;
    let (cloud, local) = ai_windows(ports, task);
    let request = files
        .codec
        .request(job, media_ref, &task.msg_id, task.attempt_id, cloud, local)
        .ok_or(Some(ErrorCode::Validation))?;
    let answer = ai.adapter.extract(request).await.map_err(|e| stop(&e))?;
    if answer.status != ExtractStatus::Ok {
        return Err(Some(ErrorCode::AiExhausted));
    }
    answer.json.ok_or(Some(ErrorCode::Validation))
}

/// Excel: Path B saves every bar pinned (then a 👍 and close 200) or nothing (the note and one
/// line per failed rule).
async fn save_sheet(
    ports: &Ports,
    files: &FilePorts,
    task: &Task,
    extract: AllotExtract,
) -> Result<(), Stop> {
    let mut ctx = WriteCtx::new(Source::Wa, task.sender.as_str());
    ctx.msg_id = Some(task.msg_id.clone());
    match files.path_b.save(ctx, extract).await {
        Ok(_) => {
            // The 👍 is best effort: a failed txn rolls back and the claim still closes.
            let _ = react(ports, &Reaction::thumbs_up(&task.chat_jid, &task.msg_id)).await;
            let _ = close(ports, task, 200, None).await;
            Ok(())
        }
        Err(e) if e.code != ErrorCode::ClaimLeaseLost && !e.fields.is_empty() => {
            let lines: Vec<String> = e.fields.iter().map(|f| f.rule.to_string()).collect();
            let _ = report_lines(ports, task, e.code, &lines).await;
            Ok(())
        }
        Err(e) => Err(stop(&e)),
    }
}

/// PDF or photo: the FR-15 weight check, then a short read summary; writes nothing.
async fn check_doc(
    ports: &Ports,
    files: &FilePorts,
    task: &Task,
    doc: DocExtract,
) -> Result<(), Stop> {
    if doc.bars.is_empty() || !doc.unsure_fields.is_empty() {
        return Err(Some(ErrorCode::Validation));
    }
    let mut failed = Vec::new();
    for bar in &doc.bars {
        let stock = files
            .stock
            .bars(&bar.bar_no)
            .await
            .map_err(|e| stop(&e))?;
        if let [one] = stock.as_slice()
            && !within(bar.weight, one.weight, one.tolerance)
        {
            failed.push(format!(
                "bar {}: weight is outside the commodity tolerance",
                bar.bar_no
            ));
        }
    }
    if !failed.is_empty() {
        let _ = report_lines(ports, task, ErrorCode::WeightTolerance, &failed).await;
        return Ok(());
    }
    let label = match doc.doc_type.as_deref() {
        Some("packing_list") => "packing list",
        Some("invoice") => "invoice",
        _ => "document",
    };
    let text = format!(
        "File read: {label}, {} bars. Checks passed.",
        doc.bars.len()
    );
    let reply = outbox_payload(&task.chat_jid, &task.msg_id, "text", &text);
    let _ = close(ports, task, 200, Some(reply)).await;
    Ok(())
}

/// `|read - stock| <= tolerance` (the Path B rule 6e); overflow fails.
fn within(read: Qty, stock: Qty, tolerance: Qty) -> bool {
    read.e4()
        .checked_sub(stock.e4())
        .and_then(i64::checked_abs)
        .is_some_and(|d| d <= tolerance.e4())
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
    enqueue(ports, reaction.kind, reaction.payload()).await
}

/// One txn: enqueue one `kind` row of `payload`, then COMMIT.
async fn enqueue(ports: &Ports, kind: OutboxKind, payload: String) -> Result<(), Error> {
    let mut tx = ports.db.tx().await?;
    ports.outbox.enqueue(&mut tx, kind, payload).await?;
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

/// `report`, with `lines` after the note, one per line (CR-177).
async fn report_lines(
    ports: &Ports,
    task: &Task,
    code: ErrorCode,
    lines: &[String],
) -> Result<(), Error> {
    let mut text = ports.notify.group_note(code)?;
    for line in lines {
        text.push('\n');
        text.push_str(line);
    }
    let reply = outbox_payload(&task.chat_jid, &task.msg_id, "text", &text);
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
