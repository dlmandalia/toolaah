//! ORDER: 52
//! Wires the WA flow ports (CR-143, D-623; 04-lld/02-w2-wiring §2 unit row `wa`): `Notify`,
//! `WaParse`, the WA `Idem`, `WaFlow` and `AiAdapter`. It runs after `wire/wa.rs` (50) and before
//! `wire/read.rs` (60).
//!
//! - `Notify` is always the CR-135 [`Notifier`].
//! - `WaParse` is always [`SettingsWaParser`]: on each call it reads the FR-60 group jids
//!   (`fr60_bullion_jid`, `fr60_delivery_jid`) from the `Settings` snapshot and runs the CR-134
//!   [`WaParser`]. A missing or blank jid is `ParseErr::Unknown`.
//! - `Idem` with a `PgDb` is one `IdemService` over `PgMsgClaimStore` on `msg_claim` (CR-114), on
//!   the reads pool, the same store `wire/wa.rs` sets (the CR-136 WA constructor is not on this
//!   base). Without a `PgDb` the slot is left as it is.
//! - `WaFlow` with a `PgDb` is the M24 `InboundFlow` (CR-158) on that same `IdemService`
//!   instance, a [`SettingsWaParser`], `Deps.db`, `Deps.outbox`, the [`Notifier`], `Deps.clock` and
//!   the `wire/apply_deal.rs` `PetiDeal` (`Deps.ledger`, same `Idem`), so `/v1/wa/*` is mounted.
//!   Without a `PgDb` it stays unset, as `Idem` does. `wire/pending_delivery.rs` (65) later wraps
//!   the `WaFlow` set here in `wire::wa::ReportFlow` (CR-203). The flow counts its tasks against
//!   the shared `StateBuilder::wa_task_limit` (`with_task_limit`, #967), one cap with that wrapper.
//! - CR-165: that `InboundFlow` also gets `with_qty_cut` over [`PgQtyCutLookup`] (the reads pool)
//!   and `StateBuilder::late_settle_service`, the M38 `SettleService` that `wire/notes.rs` (70)
//!   fills later; until then, and when it stays unset, the WA cut and answer paths get 3004.
//!   CR-166 (D-646): a premium reply answers only the OPEN `settle_prem` ask whose question row
//!   was sent with the replied-to id (`outbox.payload.gowa_msg_ids`, stored by the bridge ack in
//!   `bridge.rs`); there is no fallback to another ask. While the chat has a question not yet
//!   acked, a miss is re-checked every 250 ms for at most 5 s of real time.
//! - `AiAdapter` is an [`AiClient`] on the URL set with `StateBuilder::set_ai_adapter_url` (from
//!   `app.rs`, CR-156). With no URL, or one [`AiClient::new`] refuses, the slot stays unset (exit 4
//!   in prod).
//! - CR-175: when that client exists, the `InboundFlow` also gets `with_ai` over the same client
//!   `Arc` and a [`SettingsWaIntent`] codec, so an unreadable bullion-group text goes to job
//!   `wa_intent`. The codec reads `fr60_bullion_jid` and the chain `ai.chain.wa_intent` from
//!   `Settings` on every call (a missing or bad chain means no call: chat), sends `prompt_ver` `p1`,
//!   `schema_ver` `s1`, `input` `{"text"}` and `ctx` `{}`, and maps the answer strictly against
//!   schemas/wa_intent.schema.json. Without the client the flow has no AI path.
//! - CR-176: with a valid Settings `default_issuer` (the `wire/asks.rs` rule: a JSON integer or a
//!   JSON string of digits, above 0) the `InboundFlow` also gets `with_asks` over its own
//!   `OpenAnswer<PgAskStore>` on the reads pool for that issuer, built as `wire/asks.rs` builds
//!   the `Asks` slot (which has no getter), and a [`PgAskLookup`] on the reads pool. Both share
//!   the issuer's ASK series, so `Q-nnn` stays unique. `N more`, `Total N` and MCX fixes then go
//!   to `PetiDeal`, and a bare number or an `AMBIGUOUS` top-up or fix opens one ask. Without a
//!   valid issuer `with_asks` is left unset.
//! - CR-177: the `InboundFlow` also gets `with_files` (the WA file path, FR-63): the M28
//!   [`PassIngest`]; a [`PgMediaStore`] over `PgStorage` on the writes pool (`asset_state`, then
//!   `chunks` joined in `seq` order; only a `COMPLETE` asset is read); a [`PgStockWeights`] over
//!   `PgPathBStore::bars_by_no` (reads pool) and the `Deps.units` commodity `weight_tolerance`; a
//!   [`PgPathBSave`] that builds one `PathBService` per call over `PgPathBStore` (reads pool),
//!   `ExactAliasMatcher`, `Deps.units`, `Deps.db`, `Deps.ledger`, `Deps.clock` and an `Ingest`
//!   that returns the read sheet, as `PgAllocService` builds its Path B, and runs `path_b`; and a
//!   [`SettingsFileCodec`] that reads `ai.chain.doc_extract` / `ai.chain.allot_extract` on every
//!   call (missing or bad chain: no AI call), sends `prompt_ver` `p1`, `schema_ver` `s1`, `input`
//!   `{"media_ref"}` and `ctx` `{}`, and maps answers strictly against
//!   schemas/doc_extract.schema.json and allot_extract.schema.json. Without `Deps.units` the stock
//!   lookup and the Path B seam answer `BUSY` (fail closed). The AI is the `with_ai` client.
//!
//! - CR-179 (D-659) latency points, into the process-wide `toolaah_metrics::metrics::STAMPS` book
//!   on `Deps.clock`'s monotonic µs. The `Outbox` given to `InboundFlow::new` and `PetiDeal::new`
//!   is a [`StampOutbox`]: a successful `enqueue` of `wa_reply`, `wa_react` or `wa_file` whose
//!   payload has a `reply_to` string, and is not the 👀 reaction, records **t5** for the returned
//!   outbox id under that msg id. The `AiAdapter` given to `with_ai` (which the file path also
//!   uses) is a [`StampAi`]: when `extract` returns, Ok or Err, it records **t4** under the
//!   request's `claim_key` (the msg id). Both pass kind, payload, txn, request and result through
//!   unchanged; a payload that does not parse is ignored. They write no row: `app.rs` writes the
//!   WA row at the bridge ack, through a detached task, so a metrics error or a slow insert never
//!   changes or holds up the business result. The `AiAdapter` slot itself is not wrapped.
//!
//! `wire` does no I/O: no DB call, connect or DNS.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

use std::convert::Infallible;
use std::future::poll_fn;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::client::conn::http1::{self, SendRequest};
use hyper::header::{CONTENT_LENGTH, CONTENT_TYPE, HOST};
use hyper::rt::{Read, ReadBufCursor, Write};
use hyper::{Method, Request, Uri};
use serde_json::{Value, json};
#[cfg(feature = "postgres")]
use sqlx::{PgPool, Row};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::task::AbortHandle;
#[cfg(feature = "postgres")]
use toolaah_alloc::path_b::{PathBService, PathBStore};
#[cfg(feature = "postgres")]
use toolaah_alloc::pg::PgPathBStore;
#[cfg(feature = "postgres")]
use toolaah_asks::open_answer::OpenAnswer;
#[cfg(feature = "postgres")]
use toolaah_asks::pg::PgAskStore;
use toolaah_clock::Clock;
#[cfg(feature = "postgres")]
use toolaah_clock::SystemClock;
#[cfg(feature = "postgres")]
use toolaah_delivery::pg::DEFAULT_ISSUER_KEY;
#[cfg(feature = "postgres")]
use toolaah_docs::docstore::{AssetState, Storage};
#[cfg(feature = "postgres")]
use toolaah_docs::pg::PgStorage;
#[cfg(feature = "postgres")]
use toolaah_idem::idem::{IdemService, PgMsgClaimStore};
#[cfg(feature = "postgres")]
use toolaah_metrics::metrics::STAMPS;
use toolaah_metrics::metrics::StampBook;
use toolaah_notify::notifier::Notifier;
#[cfg(feature = "postgres")]
use toolaah_party::numbers_alias::ExactAliasMatcher;
use toolaah_ports::{
    AiAdapter, AllotExtract, AllotLine, AttemptOutcome, ChainStep, DocExtract, Error, ErrorCode,
    ExtractAttempt, ExtractBar, ExtractRequest, ExtractResponse, ExtractStatus, FixLine, Intent,
    Outbox, OutboxKind, ParseCtx, ParseErr, Settings, Side, Tx, WaParse,
};
#[cfg(feature = "postgres")]
use toolaah_ports::{AskRef, Db, Idem, Ingest, IngestErr, Ledger, Plan, Units, WriteCtx};
#[cfg(feature = "postgres")]
use toolaah_types::{AskId, IssuerId, TradeId, Version};
use toolaah_types::{Money, OutboxId, Qty};
#[cfg(feature = "postgres")]
use toolaah_wa_flow::inbound_flow::{
    AskLookup, CutTrade, InboundFlow, LookupFuture, MediaStore, PathBSave, QtyCutLookup,
    StockWeight, StockWeights,
};
use toolaah_wa_flow::inbound_flow::{FileCodec, FileJob, WaIntentCodec};
use toolaah_wa_parse::groups::GroupConfig;
use toolaah_wa_parse::wa_parser::WaParser;

use crate::state::{BoxFut, Deps, StateBuilder};
#[cfg(feature = "postgres")]
use crate::wire::apply_deal::PetiDeal;
#[cfg(feature = "postgres")]
use crate::wire::stock_alloc::PassIngest;

/// Settings key of the LKS Bullion group jid (FR-60).
const BULLION_JID_KEY: &str = "fr60_bullion_jid";
/// Settings key of the LKS Delivery group jid (FR-60).
const DELIVERY_JID_KEY: &str = "fr60_delivery_jid";
/// Added to the larger of the two windows for the whole call (04-lld/02-w2-wiring §2).
const DEADLINE_SLACK: Duration = Duration::from_millis(200);
/// The adapter path under the base URL (paths/extract.yaml).
const EXTRACT_PATH: &str = "/v1/extract";
/// Settings key of the job A provider chain (03-hld-wa-path §1 `ai.chain.<job>`).
const CHAIN_KEY: &str = "ai.chain.wa_intent";
/// Steps a chain may have (paths/extract.yaml `chain`).
const MAX_CHAIN_STEPS: usize = 4;
/// Every key of a job A answer (schemas/wa_intent.schema.json `required`).
const INTENT_KEYS: [&str; 19] = [
    "kind",
    "side",
    "party_raw",
    "party_match",
    "commodity",
    "qty",
    "unit",
    "peti",
    "premium",
    "mcx",
    "gst_incl_price",
    "price_type",
    "fix_lines",
    "total_mode",
    "delivery_hint",
    "is_limit_order",
    "reply_to_msg_id",
    "confidence",
    "unsure_fields",
];
/// Every key of a `fix_lines` item (schemas/wa_intent.schema.json `$defs.fix_line`).
const FIX_LINE_KEYS: [&str; 2] = ["peti", "mcx"];
/// The job A kinds (prompts/job_a/v1/system.txt).
const PROMPT_KINDS: [&str; 9] = [
    "booking",
    "mcx_fix",
    "premium",
    "cancel",
    "delivery_done",
    "status_query",
    "allotment_request",
    "do_request",
    "other",
];
/// Settings key of the job B provider chain (CR-177).
const DOC_CHAIN_KEY: &str = "ai.chain.doc_extract";
/// Settings key of the job C provider chain (CR-177).
const ALLOT_CHAIN_KEY: &str = "ai.chain.allot_extract";
/// Every key of a job B answer (schemas/doc_extract.schema.json `required`).
const DOC_KEYS: [&str; 5] = [
    "doc_type",
    "invoice_no",
    "bars",
    "confidence",
    "unsure_fields",
];
/// Every key of a job B bar (schemas/doc_extract.schema.json `$defs.bar`).
const BAR_KEYS: [&str; 2] = ["bar_no", "weight"];
/// Every key of a job C answer (schemas/allot_extract.schema.json `required`).
const ALLOT_KEYS: [&str; 3] = ["allocations", "confidence", "unsure_fields"];
/// Every key of a job C line (schemas/allot_extract.schema.json `$defs.allocation`).
const LINE_KEYS: [&str; 3] = ["party", "bar_no", "weight"];
/// A deal answer below this confidence is refused (03-hld-channels §3).
const MIN_CONFIDENCE: f64 = 0.7;

/// Sets `Notify`, `WaParse`, the WA `Idem` and `WaFlow` (with a `PgDb`) and `AiAdapter` (with a
/// usable URL); no I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    b.set_notify(Arc::new(Notifier));
    b.set_wa_parse(Arc::new(SettingsWaParser::new(deps.settings.clone())));
    let client = b
        .ai_adapter_url()
        .and_then(|url| AiClient::new(url, deps.clock.clone()).ok())
        .map(Arc::new);
    #[cfg(feature = "postgres")]
    if let Some(pg) = &deps.pg {
        let book = STAMPS.clone();
        let outbox: Arc<dyn Outbox> = Arc::new(StampOutbox::new(
            deps.outbox.clone(),
            deps.clock.clone(),
            book.clone(),
        ));
        let store = PgMsgClaimStore::new(pg.reads().clone(), deps.clock.clone());
        let idem: Arc<dyn Idem> = Arc::new(IdemService::new(deps.clock.clone(), Arc::new(store)));
        b.set_idem(idem.clone());
        let apply = PetiDeal::new(
            deps.db.clone(),
            idem.clone(),
            outbox.clone(),
            deps.ledger.clone(),
            deps.clock.clone(),
        );
        let flow = InboundFlow::new(
            idem,
            Arc::new(SettingsWaParser::new(deps.settings.clone())),
            deps.db.clone(),
            outbox,
            Arc::new(Notifier),
            deps.clock.clone(),
            Arc::new(apply),
        )
        .with_task_limit(b.wa_task_limit())
        .with_qty_cut(
            Arc::new(PgQtyCutLookup::new(pg.reads().clone())),
            b.late_settle_service(),
        );
        let flow = match &client {
            Some(client) => flow.with_ai(
                Arc::new(StampAi::new(client.clone(), deps.clock.clone(), book)),
                Arc::new(SettingsWaIntent::new(deps.settings.clone())),
            ),
            None => flow,
        };
        let flow = match default_issuer(deps.settings.as_ref()) {
            Some(issuer) => flow.with_asks(
                Arc::new(OpenAnswer::new(PgAskStore::new(pg.reads().clone(), issuer))),
                Arc::new(PgAskLookup::new(pg.reads().clone())),
            ),
            None => flow,
        };
        let units: Option<Arc<dyn Units>> = deps.units.clone().map(|u| u as Arc<dyn Units>);
        let flow = flow.with_files(
            Arc::new(PassIngest),
            Arc::new(PgMediaStore::new(pg.writes().clone())),
            Arc::new(PgStockWeights::new(pg.reads().clone(), units.clone())),
            Arc::new(PgPathBSave {
                pool: pg.reads().clone(),
                units,
                db: deps.db.clone(),
                ledger: deps.ledger.clone(),
                clock: deps.clock.clone(),
            }),
            Arc::new(SettingsFileCodec::new(deps.settings.clone())),
        );
        b.set_wa_flow(Arc::new(flow));
    }
    if let Some(client) = client {
        b.set_ai_adapter(client);
    }
}

/// The `AiAdapter` decorator that records t4 under `ExtractRequest.claim_key` when `extract`
/// returns, Ok or Err (CR-179); the result passes through unchanged.
pub struct StampAi {
    inner: Arc<dyn AiAdapter>,
    clock: Arc<dyn Clock>,
    book: Arc<StampBook>,
}

impl StampAi {
    /// Wraps `inner`, stamping on `clock` into `book`.
    pub fn new(inner: Arc<dyn AiAdapter>, clock: Arc<dyn Clock>, book: Arc<StampBook>) -> StampAi {
        StampAi { inner, clock, book }
    }
}

impl AiAdapter for StampAi {
    // Hand-written `async_trait` shape: `async-trait` is a dev-dependency of core-bin only.
    fn extract<'life0, 'async_trait>(
        &'life0 self,
        req: ExtractRequest,
    ) -> BoxFut<'async_trait, ExtractResponse>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let key = req.claim_key.clone();
            let res = self.inner.extract(req).await;
            self.book.wa_ai(&key, self.clock.monotonic());
            res
        })
    }
}

/// The `Outbox` decorator that records t5 for a WA reply (CR-179): on a successful `enqueue` of
/// `wa_reply`, `wa_react` or `wa_file` whose payload has a `reply_to` string and is not the 👀
/// reaction, the returned id with that msg id. Kind, payload, txn and result are unchanged.
pub struct StampOutbox {
    inner: Arc<dyn Outbox>,
    clock: Arc<dyn Clock>,
    book: Arc<StampBook>,
}

impl StampOutbox {
    /// Wraps `inner`, stamping on `clock` into `book`.
    pub fn new(inner: Arc<dyn Outbox>, clock: Arc<dyn Clock>, book: Arc<StampBook>) -> StampOutbox {
        StampOutbox { inner, clock, book }
    }
}

/// The `reply_to` of a WA reply payload, unless it is the 👀 reaction or does not parse.
fn reply_to(kind: OutboxKind, payload: &str) -> Option<String> {
    if !matches!(
        kind,
        OutboxKind::WaReply | OutboxKind::WaReact | OutboxKind::WaFile
    ) {
        return None;
    }
    let v: Value = serde_json::from_str(payload).ok()?;
    if v.get("emoji").and_then(Value::as_str) == Some("👀") {
        return None;
    }
    v.get("reply_to").and_then(Value::as_str).map(str::to_owned)
}

impl Outbox for StampOutbox {
    // Hand-written `async_trait` shape: `async-trait` is a dev-dependency of core-bin only.
    fn enqueue<'life0, 'life1, 'async_trait>(
        &'life0 self,
        tx: &'life1 mut Box<dyn Tx>,
        kind: OutboxKind,
        payload: String,
    ) -> BoxFut<'async_trait, OutboxId>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let msg_id = reply_to(kind, &payload);
            let id = self.inner.enqueue(tx, kind, payload).await?;
            if let Some(msg_id) = msg_id {
                self.book.wa_reply(id, &msg_id, self.clock.monotonic());
            }
            Ok(id)
        })
    }
}

/// The trade a cut ref names; more than one row is an error.
#[cfg(feature = "postgres")]
const TRADE_BY_REF: &str = "SELECT t.id, t.version, c.base_unit FROM trade t \
     JOIN commodity c ON c.id = t.commodity_id WHERE upper(btrim(t.ref)) = upper($1)";

/// The OPEN `settle_prem` ask in chat `$1` whose question row (`outbox.ask_id`) was sent with
/// GOWA id `$2` (`payload.gowa_msg_ids`, CR-166), unless `$2` is the key of a `msg_claim` row (a
/// member's message: the WA `Idem` claims under the raw msg id).
#[cfg(feature = "postgres")]
const ASK_FOR_REPLY: &str = "SELECT a.id FROM ask a WHERE a.kind = 'settle_prem' \
     AND a.state = 'OPEN' AND a.chat_jid = $1 \
     AND EXISTS (SELECT 1 FROM outbox o WHERE o.ask_id = a.id \
     AND o.payload->'gowa_msg_ids' @> jsonb_build_array($2::text)) \
     AND NOT EXISTS (SELECT 1 FROM msg_claim m WHERE m.key = $2) \
     LIMIT 1";

/// True when chat `$1` has an OPEN `settle_prem` ask whose question row is `NEW` or `CLAIMED`
/// (queued or handed out, not yet acked), and `$2` is not the key of a `msg_claim` row.
#[cfg(feature = "postgres")]
const UNACKED_QUESTION: &str = "SELECT EXISTS (SELECT 1 FROM ask a JOIN outbox o ON o.ask_id = a.id \
     WHERE a.kind = 'settle_prem' AND a.state = 'OPEN' AND a.chat_jid = $1 \
     AND o.state IN ('NEW', 'CLAIMED')) \
     AND NOT EXISTS (SELECT 1 FROM msg_claim m WHERE m.key = $2)";

/// Pause between re-checks of a reply that matched no sent question yet (CR-166).
#[cfg(feature = "postgres")]
const RECHECK_STEP: Duration = Duration::from_millis(250);
/// The longest a reply waits for its question's ack (CR-166).
#[cfg(feature = "postgres")]
const RECHECK_WINDOW: Duration = Duration::from_secs(5);

/// The CR-165 `QtyCutLookup` on the `PgDb` reads pool; reads only, no lock, no write.
///
/// `settle_ask_for_reply` is an exact match (CR-166, D-646): the replied-to id must be one of the
/// GOWA ids the ask's question row was sent with, which the bridge ack stores in
/// `outbox.payload.gowa_msg_ids` (`bridge.rs`). A replied-to id that matches no sent question, or
/// is a member's message, answers no ask (`Ok(None)`); there is no fallback to another OPEN ask.
/// A reply can reach core before the ack of its question: when nothing matches and the chat has a
/// `settle_prem` question still `NEW` or `CLAIMED`, the match is re-run every [`RECHECK_STEP`] for
/// at most [`RECHECK_WINDOW`] on real time, a `SystemClock` of its own (never core's `Clock`,
/// which is a `FakeClock` in the test stack: CR-163), then `Ok(None)`. With no unacked question,
/// no wait.
#[cfg(feature = "postgres")]
pub struct PgQtyCutLookup {
    pool: PgPool,
    wait: Arc<dyn Clock>,
}

#[cfg(feature = "postgres")]
impl PgQtyCutLookup {
    /// A lookup over `pool`, re-checking on a real `SystemClock`; no I/O.
    pub fn new(pool: PgPool) -> PgQtyCutLookup {
        PgQtyCutLookup {
            pool,
            wait: Arc::new(SystemClock::new()),
        }
    }

    async fn trade(&self, reference: &str) -> Result<Option<CutTrade>, Error> {
        let rows = sqlx::query(TRADE_BY_REF)
            .bind(reference)
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        let row = match rows.as_slice() {
            [] => return Ok(None),
            [row] => row,
            _ => return Err(internal("more than one trade has this ref")),
        };
        let id: i64 = row.try_get("id").map_err(db_err)?;
        let version: i32 = row.try_get("version").map_err(db_err)?;
        let base_unit: String = row.try_get("base_unit").map_err(db_err)?;
        Ok(Some(CutTrade {
            id: TradeId::new(id),
            version: Version::new(version),
            base_unit: base_unit.trim().to_owned(),
        }))
    }

    /// The exact match, re-checked on real time while the chat has an unacked question.
    async fn ask(&self, chat_jid: &str, reply_to: &str) -> Result<Option<AskId>, Error> {
        let start = self.wait.monotonic();
        let deadline = start.checked_add(RECHECK_WINDOW).unwrap_or(start);
        loop {
            if let Some(id) = self.matched(chat_jid, reply_to).await? {
                return Ok(Some(id));
            }
            let next = self
                .wait
                .monotonic()
                .checked_add(RECHECK_STEP)
                .unwrap_or(deadline);
            if next > deadline || !self.unacked(chat_jid, reply_to).await? {
                return Ok(None);
            }
            self.wait.sleep_until(next).await;
        }
    }

    async fn matched(&self, chat_jid: &str, reply_to: &str) -> Result<Option<AskId>, Error> {
        sqlx::query_scalar::<_, i64>(ASK_FOR_REPLY)
            .bind(chat_jid)
            .bind(reply_to)
            .fetch_optional(&self.pool)
            .await
            .map(|id| id.map(AskId::new))
            .map_err(db_err)
    }

    async fn unacked(&self, chat_jid: &str, reply_to: &str) -> Result<bool, Error> {
        sqlx::query_scalar::<_, bool>(UNACKED_QUESTION)
            .bind(chat_jid)
            .bind(reply_to)
            .fetch_one(&self.pool)
            .await
            .map_err(db_err)
    }
}

#[cfg(feature = "postgres")]
impl QtyCutLookup for PgQtyCutLookup {
    fn trade_by_ref<'a>(&'a self, reference: &'a str) -> LookupFuture<'a, Option<CutTrade>> {
        Box::pin(self.trade(reference))
    }

    fn settle_ask_for_reply<'a>(
        &'a self,
        chat_jid: &'a str,
        reply_to_msg_id: &'a str,
    ) -> LookupFuture<'a, Option<AskId>> {
        Box::pin(self.ask(chat_jid, reply_to_msg_id))
    }
}

/// The Settings `default_issuer` by the `wire/asks.rs` rule: a JSON integer or a JSON string of
/// digits, above 0. `None` when missing or not an issuer id.
#[cfg(feature = "postgres")]
fn default_issuer(settings: &dyn Settings) -> Option<IssuerId> {
    let text = settings.get(DEFAULT_ISSUER_KEY).ok()?.value;
    let text = text.trim();
    let raw = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(text);
    raw.parse::<i64>()
        .ok()
        .filter(|i| *i > 0)
        .map(IssuerId::new)
}

/// The oldest ask whose `claim_key` is `$1` (`ask.claim_key` is not unique).
#[cfg(feature = "postgres")]
const ASK_FOR_CLAIM: &str = "SELECT id, q_no FROM ask WHERE claim_key = $1 ORDER BY id LIMIT 1";

/// The CR-176 `AskLookup` on the `PgDb` reads pool; one read, no lock, no write.
#[cfg(feature = "postgres")]
pub struct PgAskLookup {
    pool: PgPool,
}

#[cfg(feature = "postgres")]
impl PgAskLookup {
    /// A lookup over `pool`; no I/O.
    pub fn new(pool: PgPool) -> PgAskLookup {
        PgAskLookup { pool }
    }

    async fn ask(&self, claim_key: &str) -> Result<Option<AskRef>, Error> {
        let row: Option<(i64, String)> = sqlx::query_as(ASK_FOR_CLAIM)
            .bind(claim_key)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(row.map(|(id, q_no)| AskRef::new(AskId::new(id), q_no)))
    }
}

#[cfg(feature = "postgres")]
impl AskLookup for PgAskLookup {
    fn ask_for_claim<'a>(&'a self, claim_key: &'a str) -> LookupFuture<'a, Option<AskRef>> {
        Box::pin(self.ask(claim_key))
    }
}

/// The CR-177 `MediaStore` over `PgStorage`: the `COMPLETE` asset's chunks joined in `seq` order;
/// reads only.
#[cfg(feature = "postgres")]
pub struct PgMediaStore {
    storage: PgStorage,
}

#[cfg(feature = "postgres")]
impl PgMediaStore {
    /// A store over `pool` (the writes pool, as `wire/docs.rs`); no I/O.
    pub fn new(pool: PgPool) -> PgMediaStore {
        PgMediaStore {
            storage: PgStorage::new(pool),
        }
    }

    async fn bytes(&self, sha256: [u8; 32]) -> Result<Option<Vec<u8>>, Error> {
        if self.storage.asset_state(sha256).await? != Some(AssetState::Complete) {
            return Ok(None);
        }
        let mut chunks = self.storage.chunks(sha256).await?;
        chunks.sort_by_key(|(seq, _)| *seq);
        Ok(Some(
            chunks.into_iter().flat_map(|(_, part)| part).collect(),
        ))
    }
}

#[cfg(feature = "postgres")]
impl MediaStore for PgMediaStore {
    fn complete_bytes<'a>(&'a self, sha256: [u8; 32]) -> LookupFuture<'a, Option<Vec<u8>>> {
        Box::pin(self.bytes(sha256))
    }
}

/// `BUSY` for a file seam that has no `Units` snapshot (fail closed).
#[cfg(feature = "postgres")]
fn no_units() -> Error {
    Error::new(ErrorCode::Busy, "no units snapshot for the WA file path")
}

/// The CR-177 `StockWeights` over `PgPathBStore::bars_by_no` and the M06 commodity tolerance.
#[cfg(feature = "postgres")]
pub struct PgStockWeights {
    store: PgPathBStore,
    units: Option<Arc<dyn Units>>,
}

#[cfg(feature = "postgres")]
impl PgStockWeights {
    /// A lookup over `pool` (reads) and `units`; no I/O.
    pub fn new(pool: PgPool, units: Option<Arc<dyn Units>>) -> PgStockWeights {
        PgStockWeights {
            store: PgPathBStore::new(pool),
            units,
        }
    }

    async fn weights(&self, bar_no: &str) -> Result<Vec<StockWeight>, Error> {
        let units = self.units.as_ref().ok_or_else(no_units)?;
        let bars = self.store.bars_by_no(bar_no).await?;
        bars.iter()
            .map(|bar| {
                Ok(StockWeight {
                    weight: bar.weight,
                    tolerance: units.commodity(bar.commodity_id)?.weight_tolerance,
                })
            })
            .collect()
    }
}

#[cfg(feature = "postgres")]
impl StockWeights for PgStockWeights {
    fn bars<'a>(&'a self, bar_no: &'a str) -> LookupFuture<'a, Vec<StockWeight>> {
        Box::pin(self.weights(bar_no))
    }
}

/// The CR-177 `PathBSave`: one `PathBService` per call, as `PgAllocService` builds its Path B,
/// whose `Ingest` hands back the sheet already read.
#[cfg(feature = "postgres")]
pub struct PgPathBSave {
    pool: PgPool,
    units: Option<Arc<dyn Units>>,
    db: Arc<dyn Db>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
}

#[cfg(feature = "postgres")]
impl PgPathBSave {
    async fn run(&self, ctx: WriteCtx, extract: AllotExtract) -> Result<Plan, Error> {
        let units = self.units.clone().ok_or_else(no_units)?;
        let service = PathBService::new(
            Arc::new(ReadSheet(extract)),
            Arc::new(ExactAliasMatcher::default()),
            units,
            self.db.clone(),
            self.ledger.clone(),
            self.clock.clone(),
            PgPathBStore::new(self.pool.clone()),
        );
        // The sheet is already read, so no file bytes are passed.
        service.path_b(&ctx, Vec::new()).await
    }
}

#[cfg(feature = "postgres")]
impl PathBSave for PgPathBSave {
    fn save<'a>(&'a self, ctx: WriteCtx, extract: AllotExtract) -> LookupFuture<'a, Plan> {
        Box::pin(self.run(ctx, extract))
    }
}

/// An `Ingest` that returns one sheet already read (by M28 or the AI); `doc_extract` is `Layout`.
#[cfg(feature = "postgres")]
struct ReadSheet(AllotExtract);

#[cfg(feature = "postgres")]
impl Ingest for ReadSheet {
    fn doc_extract(&self, _file: &[u8]) -> Result<DocExtract, IngestErr> {
        Err(IngestErr::Layout)
    }

    fn allot_extract(&self, _file: &[u8]) -> Result<AllotExtract, IngestErr> {
        Ok(self.0.clone())
    }
}

/// sqlx errors as in `toolaah-db`: pool timeout and `55P03` are `BUSY`, `40001`/`40P01` are
/// `RETRY_EXHAUSTED`, the rest `INTERNAL`; fixed details only.
#[cfg(feature = "postgres")]
fn db_err(e: sqlx::Error) -> Error {
    let code = match &e {
        sqlx::Error::PoolTimedOut => ErrorCode::Busy,
        sqlx::Error::Database(db) => match db.code().as_deref() {
            Some("55P03") => ErrorCode::Busy,
            Some("40001" | "40P01") => ErrorCode::RetryExhausted,
            _ => ErrorCode::Internal,
        },
        _ => ErrorCode::Internal,
    };
    Error::new(code, "qty-cut lookup: database error")
}

/// `WaParse` over the FR-60 group jids in `Settings`, read on every call.
pub struct SettingsWaParser {
    settings: Arc<dyn Settings>,
}

impl SettingsWaParser {
    /// A parser reading the group jids from `settings`.
    pub fn new(settings: Arc<dyn Settings>) -> SettingsWaParser {
        SettingsWaParser { settings }
    }
}

impl WaParse for SettingsWaParser {
    /// `WaParser::parse` with the current group jids; `Unknown` when either is missing or blank.
    fn parse(&self, text: &str, ctx: &ParseCtx) -> Result<Intent, ParseErr> {
        let bullion = group_jid(self.settings.as_ref(), BULLION_JID_KEY);
        let delivery = group_jid(self.settings.as_ref(), DELIVERY_JID_KEY);
        let (Some(bullion), Some(delivery)) = (bullion, delivery) else {
            return Err(ParseErr::Unknown);
        };
        WaParser::new(GroupConfig::new(&bullion, &delivery)).parse(text, ctx)
    }
}

/// A Settings group jid: a non-blank JSON string, quotes stripped and trimmed (as
/// `toolaah_delivery::pg::carry_settle_hook::delivery_jid`).
fn group_jid(settings: &dyn Settings, key: &str) -> Option<String> {
    let text = settings.get(key).ok()?.value;
    text.trim()
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .map(str::trim)
        .filter(|j| !j.is_empty())
        .map(str::to_owned)
}

/// The CR-175 `WaIntentCodec` over `Settings`: job `wa_intent` requests for the bullion group and
/// a strict mapping of the answer (module doc).
pub struct SettingsWaIntent {
    settings: Arc<dyn Settings>,
}

impl SettingsWaIntent {
    /// A codec reading the bullion jid and the chain from `settings` on every call.
    pub fn new(settings: Arc<dyn Settings>) -> SettingsWaIntent {
        SettingsWaIntent { settings }
    }
}

impl WaIntentCodec for SettingsWaIntent {
    /// `Ok(None)` unless `chat_jid` is the bullion group; `Err` when the chain is missing or bad.
    fn request(
        &self,
        chat_jid: &str,
        text: &str,
        claim_key: &str,
        attempt_id: i32,
        cloud_window_ms: u32,
        local_deadline_ms: u32,
    ) -> Result<Option<ExtractRequest>, Error> {
        if group_jid(self.settings.as_ref(), BULLION_JID_KEY).as_deref() != Some(chat_jid) {
            return Ok(None);
        }
        let chain = chain_steps(&self.settings.get(CHAIN_KEY)?.value)?;
        let input = serde_json::to_string(&json!({ "text": text }))
            .map_err(|_| internal("extract input not encoded"))?;
        let mut req = ExtractRequest::default();
        req.job = "wa_intent".to_owned();
        req.prompt_ver = "p1".to_owned();
        req.schema_ver = "s1".to_owned();
        req.input = input;
        req.ctx = "{}".to_owned();
        req.chain = chain;
        req.claim_key = claim_key.to_owned();
        req.attempt_id = attempt_id;
        req.cloud_window_ms = cloud_window_ms;
        req.local_deadline_ms = local_deadline_ms;
        Ok(Some(req))
    }

    fn intent(&self, json: &str) -> Result<Option<Intent>, Error> {
        wa_intent(json)
    }
}

/// The CR-177 `FileCodec` over `Settings`: job `doc_extract` / `allot_extract` requests with input
/// `{"media_ref"}` and a strict mapping of the answers (module doc).
pub struct SettingsFileCodec {
    settings: Arc<dyn Settings>,
}

impl SettingsFileCodec {
    /// A codec reading the job chains from `settings` on every call.
    pub fn new(settings: Arc<dyn Settings>) -> SettingsFileCodec {
        SettingsFileCodec { settings }
    }
}

impl FileCodec for SettingsFileCodec {
    /// `None` when the job's chain is missing or bad.
    fn request(
        &self,
        job: FileJob,
        media_ref: &str,
        claim_key: &str,
        attempt_id: i32,
        cloud_window_ms: u32,
        local_deadline_ms: u32,
    ) -> Option<ExtractRequest> {
        let (name, key) = match job {
            FileJob::Doc => ("doc_extract", DOC_CHAIN_KEY),
            FileJob::Allot => ("allot_extract", ALLOT_CHAIN_KEY),
        };
        let chain = chain_steps(&self.settings.get(key).ok()?.value).ok()?;
        let mut req = ExtractRequest::default();
        req.job = name.to_owned();
        req.prompt_ver = "p1".to_owned();
        req.schema_ver = "s1".to_owned();
        req.input = serde_json::to_string(&json!({ "media_ref": media_ref })).ok()?;
        req.ctx = "{}".to_owned();
        req.chain = chain;
        req.claim_key = claim_key.to_owned();
        req.attempt_id = attempt_id;
        req.cloud_window_ms = cloud_window_ms;
        req.local_deadline_ms = local_deadline_ms;
        Some(req)
    }

    fn doc(&self, json: &str) -> Result<DocExtract, Error> {
        doc_extract(json)
    }

    fn allot(&self, json: &str) -> Result<AllotExtract, Error> {
        allot_extract(json)
    }
}

fn bad_file_answer() -> Error {
    Error::new(
        ErrorCode::Validation,
        "AI answer does not match the file schema",
    )
}

/// A job B answer mapped strictly against schemas/doc_extract.schema.json (1001 on any mismatch).
fn doc_extract(text: &str) -> Result<DocExtract, Error> {
    let v: Value = serde_json::from_str(text).map_err(|_| bad_file_answer())?;
    let o = v.as_object().ok_or_else(bad_file_answer)?;
    file_keys(o, &DOC_KEYS)?;
    let mut doc = DocExtract::default();
    doc.doc_type = file_opt_str(&o["doc_type"])?;
    doc.invoice_no = file_opt_str(&o["invoice_no"])?;
    for bar in o["bars"].as_array().ok_or_else(bad_file_answer)? {
        let b = bar.as_object().ok_or_else(bad_file_answer)?;
        file_keys(b, &BAR_KEYS)?;
        let bar_no = b["bar_no"].as_str().ok_or_else(bad_file_answer)?;
        doc.bars
            .push(ExtractBar::new(bar_no, file_weight(&b["weight"])?));
    }
    file_confidence(&o["confidence"])?;
    doc.unsure_fields = file_unsure(&o["unsure_fields"])?;
    Ok(doc)
}

/// A job C answer mapped strictly against schemas/allot_extract.schema.json (1001 on any
/// mismatch).
fn allot_extract(text: &str) -> Result<AllotExtract, Error> {
    let v: Value = serde_json::from_str(text).map_err(|_| bad_file_answer())?;
    let o = v.as_object().ok_or_else(bad_file_answer)?;
    file_keys(o, &ALLOT_KEYS)?;
    let mut sheet = AllotExtract::default();
    for line in o["allocations"].as_array().ok_or_else(bad_file_answer)? {
        let l = line.as_object().ok_or_else(bad_file_answer)?;
        file_keys(l, &LINE_KEYS)?;
        let party = l["party"].as_str().ok_or_else(bad_file_answer)?;
        let bar_no = l["bar_no"].as_str().ok_or_else(bad_file_answer)?;
        sheet
            .allocations
            .push(AllotLine::new(party, bar_no, file_weight(&l["weight"])?));
    }
    file_confidence(&o["confidence"])?;
    sheet.unsure_fields = file_unsure(&o["unsure_fields"])?;
    Ok(sheet)
}

/// `o` has exactly `keys`.
fn file_keys(o: &serde_json::Map<String, Value>, keys: &[&str]) -> Result<(), Error> {
    if o.len() == keys.len() && keys.iter().all(|k| o.contains_key(*k)) {
        Ok(())
    } else {
        Err(bad_file_answer())
    }
}

/// A string or null.
fn file_opt_str(v: &Value) -> Result<Option<String>, Error> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.clone())),
        _ => Err(bad_file_answer()),
    }
}

/// A `^-?[0-9]+$` string that fits i64, as a 1e-4 `Qty`.
fn file_weight(v: &Value) -> Result<Qty, Error> {
    let s = v.as_str().ok_or_else(bad_file_answer)?;
    let digits = s.strip_prefix('-').unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad_file_answer());
    }
    s.parse::<i64>()
        .map(Qty::from_e4)
        .map_err(|_| bad_file_answer())
}

/// A number from 0 to 1.
fn file_confidence(v: &Value) -> Result<(), Error> {
    v.as_f64()
        .filter(|c| (0.0..=1.0).contains(c))
        .map(|_| ())
        .ok_or_else(bad_file_answer)
}

/// An array of distinct strings.
fn file_unsure(v: &Value) -> Result<Vec<String>, Error> {
    let mut out: Vec<String> = Vec::new();
    for field in v.as_array().ok_or_else(bad_file_answer)? {
        let field = field.as_str().ok_or_else(bad_file_answer)?;
        if out.iter().any(|f| f == field) {
            return Err(bad_file_answer());
        }
        out.push(field.to_owned());
    }
    Ok(out)
}

/// `ai.chain.wa_intent`: a JSON array of 1 to 4 `{provider, cap_ms}` (non-empty provider; `cap_ms`
/// an integer >= 1 or null); anything else is 1001.
fn chain_steps(text: &str) -> Result<Vec<ChainStep>, Error> {
    let bad = || {
        Error::new(
            ErrorCode::Validation,
            "ai.chain.wa_intent is not a valid chain",
        )
    };
    let v: Value = serde_json::from_str(text).map_err(|_| bad())?;
    let steps = v
        .as_array()
        .filter(|s| (1..=MAX_CHAIN_STEPS).contains(&s.len()))
        .ok_or_else(bad)?;
    steps
        .iter()
        .map(|step| {
            let o = step.as_object().filter(|o| o.len() == 2).ok_or_else(bad)?;
            let provider = o
                .get("provider")
                .and_then(Value::as_str)
                .filter(|p| !p.is_empty())
                .ok_or_else(bad)?;
            let cap_ms = match o.get("cap_ms").ok_or_else(bad)? {
                Value::Null => None,
                cap => Some(
                    cap.as_u64()
                        .and_then(|n| u32::try_from(n).ok())
                        .filter(|n| *n >= 1)
                        .ok_or_else(bad)?,
                ),
            };
            Ok(ChainStep::new(provider, cap_ms))
        })
        .collect()
}

fn invalid() -> Error {
    Error::new(ErrorCode::Validation, "AI answer does not match wa_intent")
}

/// A job A answer mapped strictly against schemas/wa_intent.schema.json (1001 on any mismatch).
/// `booking`, `mcx_fix` and `cancel` are deals (`trade`, `fix`, `cancel`) and need confidence
/// 0.7; any other kind, a null kind or a limit order is `Ok(None)`. `party_match` and
/// `reply_to_msg_id` are checked but not taken.
fn wa_intent(text: &str) -> Result<Option<Intent>, Error> {
    let v: Value = serde_json::from_str(text).map_err(|_| invalid())?;
    let o = v.as_object().ok_or_else(invalid)?;
    exact_keys(o, &INTENT_KEYS)?;
    let kind = opt_str(&o["kind"])?;
    if kind.as_deref().is_some_and(|k| !PROMPT_KINDS.contains(&k)) {
        return Err(invalid());
    }
    let side = match &o["side"] {
        Value::Null => None,
        Value::String(s) if s == "buy" => Some(Side::Buy),
        Value::String(s) if s == "sell" => Some(Side::Sell),
        _ => return Err(invalid()),
    };
    let fix_lines = match &o["fix_lines"] {
        Value::Null => None,
        Value::Array(items) => Some(items.iter().map(fix_line).collect::<Result<Vec<_>, _>>()?),
        _ => return Err(invalid()),
    };
    let is_limit_order = match &o["is_limit_order"] {
        Value::Null => None,
        Value::Bool(b) => Some(*b),
        _ => return Err(invalid()),
    };
    let confidence = o["confidence"]
        .as_f64()
        .filter(|c| (0.0..=1.0).contains(c))
        .ok_or_else(invalid)?;
    let unsure = o["unsure_fields"].as_array().ok_or_else(invalid)?;
    let mut unsure_fields: Vec<String> = Vec::with_capacity(unsure.len());
    for field in unsure {
        let field = field.as_str().ok_or_else(invalid)?;
        if unsure_fields.iter().any(|f| f == field) {
            return Err(invalid());
        }
        unsure_fields.push(field.to_owned());
    }
    let mut intent = Intent::default();
    intent.side = side;
    intent.party_raw = opt_str(&o["party_raw"])?;
    opt_str(&o["party_match"])?;
    intent.commodity = opt_str(&o["commodity"])?;
    intent.qty = opt_i64(&o["qty"])?.map(Qty::from_e4);
    intent.unit = opt_str(&o["unit"])?;
    intent.peti = opt_peti(&o["peti"])?;
    intent.premium = opt_i64(&o["premium"])?.map(Money::from_paise);
    intent.mcx = opt_i64(&o["mcx"])?.map(Money::from_paise);
    intent.gst_incl_price = opt_i64(&o["gst_incl_price"])?.map(Money::from_paise);
    intent.price_type = opt_str(&o["price_type"])?;
    intent.fix_lines = fix_lines;
    intent.total_mode = opt_str(&o["total_mode"])?;
    intent.delivery_hint = opt_str(&o["delivery_hint"])?;
    intent.is_limit_order = is_limit_order;
    opt_str(&o["reply_to_msg_id"])?;
    intent.unsure_fields = unsure_fields;
    let deal = match kind.as_deref() {
        Some("booking") => "trade",
        Some("mcx_fix") => "fix",
        Some("cancel") => "cancel",
        _ => return Ok(None),
    };
    if is_limit_order == Some(true) {
        return Ok(None);
    }
    if confidence < MIN_CONFIDENCE {
        return Err(invalid());
    }
    intent.kind = Some(deal.to_owned());
    Ok(Some(intent))
}

/// `o` has exactly `keys`, no more and no fewer.
fn exact_keys(o: &serde_json::Map<String, Value>, keys: &[&str]) -> Result<(), Error> {
    if o.len() == keys.len() && keys.iter().all(|k| o.contains_key(*k)) {
        Ok(())
    } else {
        Err(invalid())
    }
}

/// A `fix_lines` item: exactly `peti` and `mcx`.
fn fix_line(item: &Value) -> Result<FixLine, Error> {
    let o = item.as_object().ok_or_else(invalid)?;
    exact_keys(o, &FIX_LINE_KEYS)?;
    let mut line = FixLine::default();
    line.peti = opt_peti(&o["peti"])?;
    line.mcx = opt_i64(&o["mcx"])?.map(Money::from_paise);
    Ok(line)
}

/// A string or null.
fn opt_str(v: &Value) -> Result<Option<String>, Error> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.clone())),
        _ => Err(invalid()),
    }
}

/// A `^-?[0-9]+$` string that fits i64, or null.
fn opt_i64(v: &Value) -> Result<Option<i64>, Error> {
    let s = match v {
        Value::Null => return Ok(None),
        Value::String(s) => s,
        _ => return Err(invalid()),
    };
    let digits = s.strip_prefix('-').unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    s.parse::<i64>().map(Some).map_err(|_| invalid())
}

/// An integer from 0 to `u32::MAX`, or null.
fn opt_peti(v: &Value) -> Result<Option<u32>, Error> {
    match v {
        Value::Null => Ok(None),
        n => n
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(Some)
            .ok_or_else(invalid),
    }
}

/// The `AiAdapter` port as an HTTP/1.1 client of the ai-adapter's `POST {url}/v1/extract`
/// (paths/extract.yaml; 04-lld/02-w2-wiring §2).
///
/// One request per call, never retried. The whole call is bounded by the larger of
/// `cloud_window_ms` and `local_deadline_ms` plus 200 ms on the `Clock` (3003). `exhausted` is
/// 3002, a problem body with `code_num` 3004 is 3004, anything else that is not `ok` is 9001.
/// Idle connections are kept for reuse; a failed or timed-out one is dropped.
pub struct AiClient {
    host: String,
    port: u16,
    /// `Host` header value: host and port, no userinfo.
    authority: String,
    /// The extract path, with the URL's own path in front.
    path: String,
    clock: Arc<dyn Clock>,
    idle: Mutex<Vec<Conn>>,
}

impl AiClient {
    /// A client for `url` (`http://host[:port][/path]`); no I/O. Any other scheme or an
    /// unparsable URL is 9001 (the URL is not echoed).
    pub fn new(url: &str, clock: Arc<dyn Clock>) -> Result<AiClient, Error> {
        let bad = || {
            Error::new(
                ErrorCode::Internal,
                "ai_adapter.url is not an http://host URL",
            )
        };
        let uri: Uri = url.parse().map_err(|_| bad())?;
        if uri.scheme_str() != Some("http") || uri.query().is_some() {
            return Err(bad());
        }
        let auth = uri.authority().ok_or_else(bad)?;
        let host = auth.host();
        if host.is_empty() {
            return Err(bad());
        }
        let port = auth.port_u16().unwrap_or(80);
        let authority = match auth.port_u16() {
            Some(p) => format!("{host}:{p}"),
            None => host.to_owned(),
        };
        let base = uri.path().trim_end_matches('/');
        Ok(AiClient {
            host: host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_owned(),
            port,
            authority,
            path: format!("{base}{EXTRACT_PATH}"),
            clock,
            idle: Mutex::new(Vec::new()),
        })
    }

    /// One extract call under the deadline; its outcome is logged (CR-175).
    async fn call(&self, req: ExtractRequest) -> Result<ExtractResponse, Error> {
        let body = request_body(&req)?;
        let window = req.cloud_window_ms.max(req.local_deadline_ms);
        let limit = Duration::from_millis(u64::from(window)) + DEADLINE_SLACK;
        let now = self.clock.monotonic();
        let until = now.checked_add(limit).unwrap_or(now);
        let res = tokio::select! {
            res = self.send(body) => res,
            () = self.clock.sleep_until(until) => Err(Error::new(
                ErrorCode::Deadline,
                format!("ai-adapter gave no answer within {} ms", limit.as_millis()),
            )),
        };
        log_extract(&req, &res);
        res
    }

    /// Sends `body` once on an idle or new connection and maps the answer. The connection goes
    /// back to the idle set only after the full response is read.
    async fn send(&self, body: Bytes) -> Result<ExtractResponse, Error> {
        // An idle connection the adapter has closed is dropped before anything is sent on it.
        let mut conn = loop {
            match self.take_idle() {
                Some(mut conn) => {
                    if conn.tx.ready().await.is_ok() {
                        break conn;
                    }
                }
                None => {
                    let mut conn = self.connect().await?;
                    conn.tx
                        .ready()
                        .await
                        .map_err(|_| internal("ai-adapter connection closed"))?;
                    break conn;
                }
            }
        };
        let len = body.len();
        let req = Request::builder()
            .method(Method::POST)
            .uri(self.path.as_str())
            .header(HOST, self.authority.as_str())
            .header(CONTENT_TYPE, "application/json")
            .header(CONTENT_LENGTH, len)
            .body(OneFrame(Some(body)))
            .map_err(|_| internal("ai-adapter request not built"))?;
        let res = conn
            .tx
            .send_request(req)
            .await
            .map_err(|_| internal("ai-adapter request failed"))?;
        let status = res.status().as_u16();
        let bytes = read_body(res.into_body()).await?;
        self.put_idle(conn);
        map_response(status, &bytes)
    }

    /// An idle connection that is still open, if any.
    fn take_idle(&self) -> Option<Conn> {
        let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some(conn) = idle.pop() {
            if !conn.tx.is_closed() {
                return Some(conn);
            }
        }
        None
    }

    fn put_idle(&self, conn: Conn) {
        if !conn.tx.is_closed() {
            self.idle
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(conn);
        }
    }

    /// A new HTTP/1.1 connection, its driver task on `tokio::spawn`.
    async fn connect(&self) -> Result<Conn, Error> {
        let tcp = TcpStream::connect((self.host.as_str(), self.port))
            .await
            .map_err(|_| internal("ai-adapter connect failed"))?;
        let (tx, driver) = http1::handshake(Io(tcp))
            .await
            .map_err(|_| internal("ai-adapter handshake failed"))?;
        let task = tokio::spawn(async move {
            // A broken connection only ends this task; the caller sees it on its own request.
            let _ = driver.await;
        });
        Ok(Conn {
            tx,
            task: task.abort_handle(),
        })
    }
}

impl AiAdapter for AiClient {
    // Hand-written `async_trait` shape: `async-trait` is a dev-dependency of core-bin only.
    fn extract<'life0, 'async_trait>(
        &'life0 self,
        req: ExtractRequest,
    ) -> BoxFut<'async_trait, ExtractResponse>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.call(req))
    }
}

/// One line per extract: job, claim key, attempt id and the answer's provider and attempts, or
/// the error code. No input or answer text is logged.
fn log_extract(req: &ExtractRequest, res: &Result<ExtractResponse, Error>) {
    let outcome = match res {
        Ok(r) => {
            let attempts: Vec<String> = r
                .attempts
                .iter()
                .map(|a| format!("{}:{:?}", a.provider, a.outcome))
                .collect();
            format!(
                "ok provider={} attempts=[{}]",
                r.provider.as_deref().unwrap_or("-"),
                attempts.join(",")
            )
        }
        Err(e) => format!("err {}", e.code),
    };
    eprintln!(
        "toolaah-core-bin: ai-adapter extract job={} claim_key={} attempt_id={}: {outcome}",
        req.job, req.claim_key, req.attempt_id
    );
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

/// The paths/extract.yaml request body; `input` and `ctx` must be JSON object text (9001).
fn request_body(req: &ExtractRequest) -> Result<Bytes, Error> {
    let object = |text: &str, what: &'static str| match serde_json::from_str::<Value>(text) {
        Ok(v) if v.is_object() => Ok(v),
        _ => Err(internal(what)),
    };
    let input = object(&req.input, "extract input is not a JSON object")?;
    let ctx = object(&req.ctx, "extract ctx is not a JSON object")?;
    let chain: Vec<Value> = req
        .chain
        .iter()
        .map(|s| json!({"provider": s.provider, "cap_ms": s.cap_ms}))
        .collect();
    let body = json!({
        "job": req.job,
        "prompt_ver": req.prompt_ver,
        "schema_ver": req.schema_ver,
        "input": input,
        "ctx": ctx,
        "chain": chain,
        "claim_key": req.claim_key,
        "attempt_id": req.attempt_id,
        "cloud_window_ms": req.cloud_window_ms,
        "local_deadline_ms": req.local_deadline_ms,
    });
    serde_json::to_vec(&body)
        .map(Bytes::from)
        .map_err(|_| internal("extract body not encoded"))
}

/// Reads the whole response body.
async fn read_body(mut body: Incoming) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    while let Some(frame) = poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
        let frame = frame.map_err(|_| internal("ai-adapter response not read"))?;
        if let Ok(data) = frame.into_data() {
            out.extend_from_slice(&data);
        }
    }
    Ok(out)
}

/// The port result for an adapter answer: `ok` (200), `exhausted` (3002), busy (3004) or 9001.
fn map_response(status: u16, body: &[u8]) -> Result<ExtractResponse, Error> {
    let unparsable = || internal("ai-adapter response not understood");
    let v: Value = serde_json::from_slice(body).map_err(|_| unparsable())?;
    if v.get("code_num").and_then(Value::as_u64) == Some(u64::from(ErrorCode::Busy.num())) {
        return Err(Error::new(ErrorCode::Busy, "ai-adapter busy"));
    }
    if status != 200 {
        return Err(internal("ai-adapter answered with an error status"));
    }
    match v.get("status").and_then(Value::as_str) {
        Some("ok") => {}
        Some("exhausted") => {
            return Err(Error::new(ErrorCode::AiExhausted, "every AI step failed"));
        }
        _ => return Err(unparsable()),
    }
    let ms = |key: &str| {
        v.get(key)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0)
    };
    let text = |key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
    let mut res = ExtractResponse::new(ExtractStatus::Ok, ms("latency_ms"), ms("queue_ms"));
    res.json = match v.get("json") {
        None | Some(Value::Null) => None,
        Some(j @ Value::Object(_)) => Some(j.to_string()),
        Some(_) => return Err(unparsable()),
    };
    res.provider = text("provider");
    res.model = text("model");
    if let Some(attempts) = v.get("attempts").and_then(Value::as_array) {
        for a in attempts {
            let provider = a.get("provider").and_then(Value::as_str);
            let outcome = a.get("outcome").and_then(Value::as_str).and_then(outcome);
            let (Some(provider), Some(outcome)) = (provider, outcome) else {
                return Err(unparsable());
            };
            let ms = a
                .get("ms")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0);
            res.attempts
                .push(ExtractAttempt::new(provider, outcome, ms));
        }
    }
    Ok(res)
}

/// `attempts[].outcome` (paths/extract.yaml).
fn outcome(s: &str) -> Option<AttemptOutcome> {
    Some(match s {
        "ok" => AttemptOutcome::Ok,
        "timeout" => AttemptOutcome::Timeout,
        "limit" => AttemptOutcome::Limit,
        "error" => AttemptOutcome::Error,
        "invalid" => AttemptOutcome::Invalid,
        "skipped" => AttemptOutcome::Skipped,
        "busy" => AttemptOutcome::Busy,
        "fenced" => AttemptOutcome::Fenced,
        _ => return None,
    })
}

/// A pooled connection; dropping it stops its driver task, which closes the socket.
struct Conn {
    tx: SendRequest<OneFrame>,
    task: AbortHandle,
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A request body sent as one data frame.
struct OneFrame(Option<Bytes>);

impl Body for OneFrame {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Poll::Ready(self.get_mut().0.take().map(|b| Ok(Frame::data(b))))
    }

    fn is_end_stream(&self) -> bool {
        self.0.is_none()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.0.as_ref().map_or(0, |b| b.len() as u64))
    }
}

/// `hyper::rt` I/O over a tokio `TcpStream`, through a bounded copy (safe code only).
struct Io(TcpStream);

impl Read for Io {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        mut buf: ReadBufCursor<'_>,
    ) -> Poll<Result<(), std::io::Error>> {
        let mut chunk = [0u8; 8192];
        let n = buf.remaining().min(chunk.len());
        let mut read = ReadBuf::new(&mut chunk[..n]);
        match Pin::new(&mut self.get_mut().0).poll_read(cx, &mut read) {
            Poll::Ready(Ok(())) => {
                buf.put_slice(read.filled());
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl Write for Io {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<Result<usize, std::io::Error>> {
        Pin::new(&mut self.get_mut().0).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), std::io::Error>> {
        Pin::new(&mut self.get_mut().0).poll_flush(cx)
    }

    fn poll_shutdown(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), std::io::Error>> {
        Pin::new(&mut self.get_mut().0).poll_shutdown(cx)
    }
}
