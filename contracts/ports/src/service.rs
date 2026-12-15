//! Service ports: `Send + Sync`, object-safe for `Arc<dyn Port>`, I/O methods boxed by `async_trait`
//! (03-hld-modules §2; 04-lld/02-w2-core-bin §1 `AppState`, A28). All return `Result<T, Error>` (04-lld/00-error-codes §1).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (Cow + SmallVec<[FieldErr; 4]>, >= 256 bytes),
// so result_large_err fires on every sync method and on the mockall expectations; it is allowed here only.
#![allow(clippy::result_large_err)]

use async_trait::async_trait;
use toolaah_clock::{IstDate, Mono};
use toolaah_types::{
    AllocationId, AskId, BarId, CommodityId, DocId, EventSeq, ExcessEntryId, IssuerId,
    LegalEntityId, Money, OutboxId, PartyId, Qty, ReceiptId, TradeId, VaultId, Version,
};

use crate::bar_impact::{Bar, BarPatch, ImpactPreview};
use crate::dto::{
    AiAttemptRow, AllotRun, AskOpen, AskRef, BarIn, Claim, Commodity, DoCreate, DoWarning, DocKind,
    DocRef, DocVersion, ExcessEntryIn, ExtractRequest, ExtractResponse, InboundAck, LatencyRow,
    NewEvent, OutboxKind, Page, PageReq, Party, PartyCreate, PartyPatch, Plan, ReconFlag, Setting,
    Side, Site, StoredResult, Template, Trade, TradeCreate, TradePatch, UnitQty, VaultPack,
    VaultReceipt, WaAck, WaInbound, WaOutboxPage, WriteCtx,
};
use crate::error::{Error, ErrorCode};

/// Opaque, object-safe transaction handle from `Db::tx`; no `sqlx` type crosses the port. Dropping it
/// without `commit` rolls back (03-hld-modules §2 M01; 04-lld/00-error-codes §3 single-txn rollback).
/// One bound statement parameter on [`Tx`]. No `sqlx` type crosses the port.
/// (`I64` / `Text` / `Bool` cover the statements U1.1 issues through the adapter.)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Param {
    /// `bigint`.
    I64(i64),
    /// `text` (static or owned; no sqlx type).
    Text(std::borrow::Cow<'static, str>),
    /// `boolean`.
    Bool(bool),
}

#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait Tx: Send {
    /// Commits; returns at COMMIT return, which is the ack point (04-lld/02-w2-core-bin §1 ack rule).
    async fn commit(self: Box<Self>) -> Result<(), Error>;

    /// Runs one statement with bound parameters; returns the affected row count.
    /// Default is `INTERNAL`: only the database adapter implements this.
    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        let _ = (sql, params);
        Err(Error::new(
            ErrorCode::Internal,
            "Tx::execute is implemented only by the database adapter",
        ))
    }

    /// Runs one query; returns column 0 of the first row as `bigint`, or `None`.
    /// Default is `INTERNAL`: only the database adapter implements this.
    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        let _ = (sql, params);
        Err(Error::new(
            ErrorCode::Internal,
            "Tx::fetch_i64 is implemented only by the database adapter",
        ))
    }

    /// Runs one query; returns column 0 of the first row as `text`, or `None`.
    /// Default is `INTERNAL`: only the database adapter implements this.
    async fn fetch_text(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<String>, Error> {
        let _ = (sql, params);
        Err(Error::new(
            ErrorCode::Internal,
            "Tx::fetch_text is implemented only by the database adapter",
        ))
    }
}

/// M01 port: `Db::tx()`, quorum probe (03-hld-modules §2 M01).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait Db: Send + Sync {
    /// Begins a write transaction (03-hld-modules §2 M01; 04-lld/01-budgets-core M01).
    async fn tx(&self) -> Result<Box<dyn Tx>, Error>;
    /// Checks the sync standby quorum; `QUORUM_LOST` when it is not held (03-hld-modules §2 M01; ADR-006).
    async fn quorum_probe(&self) -> Result<(), Error>;
}

/// M02 port: `Ledger::append`, `reverse`, `verify_chain` (03-hld-modules §2 M02).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait Ledger: Send + Sync {
    /// Appends one hash-chained event in the caller's txn (03-hld-modules §2 M02; sql/0010 `event`).
    async fn append(&self, tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error>;
    /// Appends an event that reverses `reverses` (03-hld-modules §2 M02; sql/0010 `event.reverses_seq`).
    async fn reverse(
        &self,
        tx: &mut Box<dyn Tx>,
        reverses: EventSeq,
        event: NewEvent,
    ) -> Result<EventSeq, Error>;
    /// Verifies the whole hash chain; returns the last seq checked, `INTERNAL` on a break (03-hld-modules §2 M02; 04-lld/01-budgets-core M02).
    async fn verify_chain(&self) -> Result<EventSeq, Error>;
}

/// M03 port: claim, finish, CAS take-over, sweep, dup key, release own (03-hld-modules §2 M03; 04-lld/00-claim-state).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait Idem: Send + Sync {
    /// `claim(key, t0)` -> IN_PROGRESS(lease, attempt_id) or DONE(result), own short txn (03-hld-modules §2 M03).
    async fn claim(&self, key: &str, t0: Mono) -> Result<Claim, Error>;
    /// `finish(attempt_id)` in the write txn; `CLAIM_LEASE_LOST` if the attempt is not current (03-hld-modules §2 M03; 04-lld/00-claim-state §3).
    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &str,
        attempt_id: i32,
        result: StoredResult,
    ) -> Result<(), Error>;
    /// `cas_takeover()` after lease expiry; the new `attempt_id`, or `None` for dup-in-lease (03-hld-modules §2 M03; 04-lld/00-claim-state §3).
    async fn cas_takeover(&self, key: &str) -> Result<Option<i32>, Error>;
    /// `sweep()` every 10 s; returns the number of claims re-run or failed (03-hld-modules §2 M03).
    async fn sweep(&self) -> Result<u32, Error>;
    /// `dup_key()` = sha256(party_id, commodity_id, qty, premium_paise, trade_day) (03-hld-modules §2 M03; 04-lld/00-contracts-db-domain §3).
    fn dup_key(
        &self,
        party_id: PartyId,
        commodity_id: CommodityId,
        qty: Qty,
        premium_paise: Option<Money>,
        trade_day: IstDate,
    ) -> [u8; 32];
    /// `release_own(pairs)` on shutdown only: for each (key, attempt_id) this process owns, sets `lease_until = now` where the row is IN_PROGRESS and the attempt is still current (owner-checked) (03-hld-modules §2 M03; 04-lld/02-w2-core-bin §1 A27).
    async fn release_own(&self, pairs: &[(String, i32)]) -> Result<(), Error>;
}

/// M04 port: `SiteConfig::load` (03-hld-modules §2 M04; 04-lld/02-w2-core-bin §3).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait SiteConfig: Send + Sync {
    /// Loads and validates `site.toml` once at start-up (03-hld-modules §2 M04; schemas/site.schema.json).
    fn load(&self, path: &str) -> Result<Site, Error>;
}

/// M04 port: `Settings::get/set` (versioned) (03-hld-modules §2 M04).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait Settings: Send + Sync {
    /// Reads a setting from the snapshot (03-hld-modules §2 M04; paths/settings.yaml `GET /settings/{key}`).
    fn get(&self, key: &str) -> Result<Setting, Error>;
    /// Writes a new version; `VERSION_STALE` if `expected` is not current (03-hld-modules §2 M04; paths/settings.yaml `PATCH`).
    async fn set(
        &self,
        ctx: &WriteCtx,
        key: &str,
        expected: Version,
        value: String,
    ) -> Result<Setting, Error>;
}

/// M05 port: `PartyService` (03-hld-modules §2 M05; paths/parties.yaml).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait PartyService: Send + Sync {
    /// `POST /parties` (paths/parties.yaml).
    async fn create(&self, ctx: &WriteCtx, body: PartyCreate) -> Result<Party, Error>;
    /// `PATCH /parties/{id}` with If-Match (paths/parties.yaml).
    async fn edit(
        &self,
        ctx: &WriteCtx,
        id: PartyId,
        expected: Version,
        patch: PartyPatch,
    ) -> Result<Party, Error>;
    /// `POST /parties/{id}/aliases` with If-Match (paths/parties.yaml).
    async fn add_alias(
        &self,
        ctx: &WriteCtx,
        id: PartyId,
        expected: Version,
        alias: String,
    ) -> Result<Party, Error>;
    /// `POST /parties/{id}/numbers` with If-Match (paths/parties.yaml).
    async fn add_number(
        &self,
        ctx: &WriteCtx,
        id: PartyId,
        expected: Version,
        wa_number: String,
    ) -> Result<Party, Error>;
    /// `POST /parties/{id}/gst-cos` with If-Match (paths/parties.yaml).
    async fn add_gst_co(
        &self,
        ctx: &WriteCtx,
        id: PartyId,
        expected: Version,
        legal_entity_id: LegalEntityId,
    ) -> Result<Party, Error>;
}

/// M05 port: `AliasMatcher` (03-hld-modules §2 M05; 04-lld/01-budgets-core M05 `AliasMatcher::match(text)`).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait AliasMatcher: Send + Sync {
    /// Party for a raw name, `None` if unknown, `AMBIGUOUS` on 2+ hits (04-lld/01-budgets-core M05).
    fn match_alias(&self, text: &str) -> Result<Option<PartyId>, Error>;
}

/// M06 port: `Units::convert`, commodity rows (03-hld-modules §2 M06).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait Units: Send + Sync {
    /// Exact conversion between `unit_code`s; `VALIDATION` if inexact or overflowing (03-hld-modules §2 M06; ADR-007).
    fn convert(&self, qty: &UnitQty, to_unit: &str) -> Result<Qty, Error>;
    /// One commodity row from the snapshot (03-hld-modules §2 M06; sql/0001 `commodity`).
    fn commodity(&self, id: CommodityId) -> Result<Commodity, Error>;
}

/// M09 port: `TradeService` create/edit/fix/cancel/total/more/side-fix (03-hld-modules §2 M09; paths/trades.yaml).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait TradeService: Send + Sync {
    /// `POST /trades` (03-hld-modules §2 M09; paths/trades.yaml).
    async fn create(&self, ctx: &WriteCtx, body: TradeCreate) -> Result<Trade, Error>;
    /// `PATCH /trades/{id}` with If-Match (03-hld-modules §2 M09; paths/trades.yaml).
    async fn edit(
        &self,
        ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        patch: TradePatch,
    ) -> Result<Trade, Error>;
    /// `POST /trades/{id}/fix` `{mcx_paise}` (03-hld-modules §2 M09; paths/trades.yaml).
    async fn fix(
        &self,
        ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        mcx_paise: Money,
    ) -> Result<Trade, Error>;
    /// `POST /trades/{id}/cancel` (03-hld-modules §2 M09; paths/trades.yaml).
    async fn cancel(&self, ctx: &WriteCtx, id: TradeId, expected: Version) -> Result<Trade, Error>;
    /// `Total N`: add the missing balance up to `peti` (03-hld-modules §2 M09; 03-hld-channels §1; wa_intent `peti`).
    async fn total(
        &self,
        ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        peti: u32,
    ) -> Result<Trade, Error>;
    /// `N more` / `another N`: a new trade like `id` for `peti` (03-hld-modules §2 M09; 03-hld-channels §1).
    async fn more(&self, ctx: &WriteCtx, id: TradeId, peti: u32) -> Result<Trade, Error>;
    /// `POST /trades/{id}/side-fix` `{side}` (03-hld-modules §2 M09; paths/trades.yaml).
    async fn side_fix(
        &self,
        ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        side: Side,
    ) -> Result<Trade, Error>;
}

/// M10 port: `StockService` receipt, tolerance, dup bar (03-hld-modules §2 M10; paths/stock.yaml).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait StockService: Send + Sync {
    /// `POST /receipts` `{trade_id, bars[]}`: bars received against buy trade `trade_id`; every
    /// bar carries `brand` and `declared_weight` (03-hld-modules §2 M10; paths/stock.yaml; CR-067).
    /// `NOT_FOUND` 1003 for an unknown trade, `VALIDATION` 1001 on `trade_id` for a sell or void one.
    async fn receipt(
        &self,
        ctx: &WriteCtx,
        trade_id: TradeId,
        bars: Vec<BarIn>,
    ) -> Result<ReceiptId, Error>;
    /// `WEIGHT_TOLERANCE` if a bar weight is outside the commodity tolerance (03-hld-modules §2 M10; FR-15).
    fn tolerance(&self, commodity_id: CommodityId, weight: &UnitQty) -> Result<(), Error>;
    /// `POST /bars/{id}/same-distinct`: resolve a duplicate bar number (03-hld-modules §2 M10; paths/stock.yaml).
    async fn dup_bar(&self, ctx: &WriteCtx, id: BarId, bars: Vec<BarIn>) -> Result<(), Error>;
    /// `PATCH /bars/{id}`: partial edit of one bar (04-lld/00-contracts-api §4; paths/stock.yaml).
    /// `VERSION_STALE` 2001 on a stale `expected` (0 writes), `BAR_ALLOCATED` 2003,
    /// `WEIGHT_TOLERANCE` 2004, `NOT_FOUND` 1003.
    /// Default is `INTERNAL`: the M10 service implements this (U2.00c).
    async fn patch_bar(
        &self,
        ctx: &WriteCtx,
        id: BarId,
        expected: Version,
        patch: BarPatch,
    ) -> Result<Bar, Error> {
        let _ = (ctx, id, expected, patch);
        Err(Error::new(
            ErrorCode::Internal,
            "StockService::patch_bar is not implemented",
        ))
    }
}

/// M12 port: `AllocService` commit, re-allot, Path B (03-hld-modules §2 M12; paths/alloc.yaml).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait AllocService: Send + Sync {
    /// `POST /allotments/run`: solve and commit (03-hld-modules §2 M12; paths/alloc.yaml).
    async fn commit(&self, ctx: &WriteCtx, run: AllotRun) -> Result<Plan, Error>;
    /// Re-allot after a save COMMIT; latest `version` wins (03-hld-modules §2 M12; 04-lld/02-w2-core-bin §2 `reallot`).
    async fn reallot(&self, trade_id: TradeId, version: Version) -> Result<(), Error>;
    /// `POST /allotments/manual`: Path B xlsx upload (03-hld-modules §2 M12; paths/alloc.yaml).
    async fn path_b(&self, ctx: &WriteCtx, xlsx: Vec<u8>) -> Result<Plan, Error>;
    /// `GET /allotments/impact`: read-only preview of a trade patch; writes nothing
    /// (04-lld/00-contracts-api §4; paths/alloc.yaml). `NOT_FOUND` 1003.
    /// Default is `INTERNAL`: the M12 service implements this (U2.00d).
    async fn impact(&self, trade_id: TradeId, patch: TradePatch) -> Result<ImpactPreview, Error> {
        let _ = (trade_id, patch);
        Err(Error::new(
            ErrorCode::Internal,
            "AllocService::impact is not implemented",
        ))
    }
}

/// M13 port: `ExcessLedger` per legal co, 4 dp (03-hld-modules §2 M13; 04-lld/01-budgets-core M13).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait ExcessLedger: Send + Sync {
    /// Posts an entry in the caller's txn (04-lld/01-budgets-core M13; sql/0003 `excess_entry`).
    async fn post(
        &self,
        tx: &mut Box<dyn Tx>,
        entry: ExcessEntryIn,
    ) -> Result<ExcessEntryId, Error>;
    /// Reverses an entry in the caller's txn (04-lld/01-budgets-core M13; sql/0003 `excess_entry.reverses_id`).
    async fn reverse(
        &self,
        tx: &mut Box<dyn Tx>,
        id: ExcessEntryId,
    ) -> Result<ExcessEntryId, Error>;
}

/// M14 port: `DocStore` vN+1, sha256 (03-hld-modules §2 M14; 04-lld/01-budgets-core M14).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait DocStore: Send + Sync {
    /// Stores bytes as a sha256 asset and adds version N+1 of `doc_id` (03-hld-modules §2 M14; sql/0004 `asset`, `doc_version`).
    async fn add_version(
        &self,
        doc_id: DocId,
        bytes: Vec<u8>,
        template_ver: i32,
        snapshot: String,
    ) -> Result<DocVersion, Error>;
    /// `GET /docs/{id}/v/{n}/file` bytes (paths/docs.yaml).
    async fn file(&self, doc_id: DocId, ver: i32) -> Result<Vec<u8>, Error>;
}

/// M14 port: `Series::next` (03-hld-modules §2 M14; sql/0004 `series`).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait Series: Send + Sync {
    /// Next number from the locked series row in the caller's txn (03-hld-modules §2 M14; sql/0004 `series.next_no`).
    async fn next(
        &self,
        tx: &mut Box<dyn Tx>,
        issuer_id: IssuerId,
        kind: DocKind,
        fy: &str,
    ) -> Result<i32, Error>;
}

/// M16 port: `DoService` checks, pack, approve (03-hld-modules §2 M16; paths/do.yaml).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait DoService: Send + Sync {
    /// DO code checks; `BLOCKED_DO` on the first failure (03-hld-modules §2 M16; FR-89..91).
    /// `Ok(Some(_))` carries a warning when every check passed; a warning never blocks (CR-087).
    async fn checks(&self, body: &DoCreate) -> Result<Option<DoWarning>, Error>;
    /// `POST /dos`: assemble the pack (03-hld-modules §2 M16; paths/do.yaml; FR-118).
    async fn pack(&self, ctx: &WriteCtx, body: DoCreate) -> Result<DocRef, Error>;
    /// `POST /dos/{id}/approve` (03-hld-modules §2 M16; paths/do.yaml).
    async fn approve(&self, ctx: &WriteCtx, id: DocId) -> Result<DocRef, Error>;
}

/// M17 port: `VaultDelivery` (03-hld-modules §2 M17; 03-hld-channels §4).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait VaultDelivery: Send + Sync {
    /// `deliver(pack) -> receipt` by the vault's method (03-hld-channels §4).
    async fn deliver(&self, pack: VaultPack) -> Result<VaultReceipt, Error>;
}

/// M17 port: `TemplateStore` (03-hld-modules §2 M17; 04-lld/01-budgets-core M17 `TemplateStore::active`).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait TemplateStore: Send + Sync {
    /// Active template for a kind, vault and issuer (04-lld/01-budgets-core M17; sql/0004 `template`).
    fn active(
        &self,
        kind: DocKind,
        vault_id: Option<VaultId>,
        issuer_id: Option<IssuerId>,
    ) -> Result<Template, Error>;
}

/// M18 port: `DeliveryService` handover, extra/short (03-hld-modules §2 M18; paths/delivery.yaml).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait DeliveryService: Send + Sync {
    /// Physical handover of allocations on `delivery_date` (03-hld-modules §2 M18; sql/0003 `allocation.delivery_date`; FR-79, FR-80).
    async fn handover(
        &self,
        ctx: &WriteCtx,
        allocations: Vec<AllocationId>,
        delivery_date: IstDate,
    ) -> Result<(), Error>;
    /// Extra or short delivered weight against a trade (03-hld-modules §2 M18; FR-55, FR-56).
    async fn extra_short(
        &self,
        ctx: &WriteCtx,
        trade_id: TradeId,
        delivered: UnitQty,
        is_final: bool,
    ) -> Result<(), Error>;
}

/// M19 port: `Recon::eod`, `nightly` (03-hld-modules §2 M19).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait Recon: Send + Sync {
    /// `POST /recon/eod`: check the day's file against the DB (03-hld-modules §2 M19; paths/recon.yaml; FR-28).
    async fn eod(&self, ctx: &WriteCtx, file: Vec<u8>) -> Result<Vec<ReconFlag>, Error>;
    /// 21:00 IST invariant check (03-hld-modules §2 M19; FR-81).
    async fn nightly(&self) -> Result<Vec<ReconFlag>, Error>;
}

/// M20 port: `Asks::open/answer` Q-nnn (03-hld-modules §2 M20).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait Asks: Send + Sync {
    /// Opens an ask in its own txn (03-hld-modules §2 M20; sql/0005 `ask`).
    async fn open(&self, ask: AskOpen) -> Result<AskRef, Error>;
    /// `POST /asks/{id}/answer` `{answer}` as JSON text (03-hld-modules §2 M20; paths/asks.yaml).
    async fn answer(&self, ctx: &WriteCtx, id: AskId, answer: String) -> Result<(), Error>;
}

/// M21 port: `Outbox::enqueue` (03-hld-modules §2 M21).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait Outbox: Send + Sync {
    /// Inserts an outbox row in the caller's txn (03-hld-modules §2 M21; sql/0012 `outbox`).
    async fn enqueue(
        &self,
        tx: &mut Box<dyn Tx>,
        kind: OutboxKind,
        payload: String,
    ) -> Result<OutboxId, Error>;
}

/// M22 port: confirmations, group notes, file sends (03-hld-modules §2 M22; 04-lld/01-budgets-core M22).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait Notify: Send + Sync {
    /// Confirmation text for a saved trade (03-hld-modules §2 M22).
    fn confirmation(&self, trade: &Trade) -> Result<String, Error>;
    /// Fixed group-note text for an error code; WA never shows the code (03-hld-modules §2 M22; 04-lld/00-error-codes §3).
    fn group_note(&self, code: ErrorCode) -> Result<String, Error>;
    /// Caption for a file send (03-hld-modules §2 M22).
    fn file_send(&self, doc: &DocVersion) -> Result<String, Error>;
}

/// M24 port: `/wa/inbound` orchestration, 👀/👍 (03-hld-modules §2 M24; paths/wa.yaml).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait WaFlow: Send + Sync {
    /// Claims and starts the task; `elapsed_ms`/`budget_ms` are `X-Elapsed-Ms`/`X-Budget-Ms` (paths/wa.yaml; 04-lld/00-contracts-api §2).
    async fn inbound(
        &self,
        msg: WaInbound,
        elapsed_ms: u32,
        budget_ms: u32,
    ) -> Result<InboundAck, Error>;
}

/// M25 marker: axum routes and the edge stack; no Rust-callable contract (03-hld-modules §2 M25).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait Api: Send + Sync {}

/// M26 port: read views (03-hld-modules §2 M26; paths/read.yaml).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait Read: Send + Sync {
    /// `GET /dashboard` from `v_dashboard_party_period` (paths/read.yaml; 03-hld-modules §2 M26).
    async fn dashboard(&self, page: PageReq) -> Result<Page, Error>;
    /// `GET /status` from `v_trade_position` (paths/read.yaml; 03-hld-modules §2 M26).
    async fn status(&self, page: PageReq) -> Result<Page, Error>;
    /// `GET /pending` from `v_pending` (paths/read.yaml; 03-hld-modules §2 M26).
    async fn pending(&self, page: PageReq) -> Result<Page, Error>;
    /// `GET /events` by `object_type`, `object_id` (paths/read.yaml; 03-hld-modules §2 M26).
    async fn events(
        &self,
        object_type: Option<String>,
        object_id: Option<i64>,
        page: PageReq,
    ) -> Result<Page, Error>;
}

/// M27 port: mirror, import, shadow diff, rollback (03-hld-modules §2 M27).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait Sheet: Send + Sync {
    /// Mirrors one outbox `sheet_mirror` payload to the sheet (03-hld-modules §2 M27; sql/0012 `outbox.kind`).
    async fn mirror(&self, payload: String) -> Result<(), Error>;
    /// Imports sheet history (03-hld-modules §2 M27; FR-41).
    async fn import(&self, ctx: &WriteCtx) -> Result<(), Error>;
    /// Logs shadow diffs against the sheet; returns how many (03-hld-modules §2 M27; FR-41).
    async fn shadow_diff(&self) -> Result<u32, Error>;
    /// Rolls back to the sheet as master (03-hld-modules §2 M27).
    async fn rollback(&self, ctx: &WriteCtx) -> Result<(), Error>;
}

/// M29 port: `POST /v1/extract` (03-hld-modules §2 M29; paths/extract.yaml).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait AiAdapter: Send + Sync {
    /// Runs the job's provider chain (paths/extract.yaml; 04-lld/00-contracts-api §3).
    async fn extract(&self, req: ExtractRequest) -> Result<ExtractResponse, Error>;
}

/// M30 marker: prompt files and golden sets; no Rust-callable contract (03-hld-modules §2 M30).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait Prompts: Send + Sync {}

/// M31 port: the three core operations the bridge uses (03-hld-modules §2 M31; paths/wa.yaml).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait WaBridge: Send + Sync {
    /// `POST /wa/inbound` (paths/wa.yaml).
    async fn inbound(
        &self,
        msg: WaInbound,
        elapsed_ms: u32,
        budget_ms: u32,
    ) -> Result<InboundAck, Error>;
    /// `GET /wa/outbox?cursor&wait_ms` long-poll, `wait_ms` <= 25000 (paths/wa.yaml).
    async fn outbox(&self, cursor: Option<String>, wait_ms: u32) -> Result<WaOutboxPage, Error>;
    /// `POST /wa/outbox/{id}/ack` (paths/wa.yaml).
    async fn ack(&self, id: OutboxId, ack: WaAck) -> Result<(), Error>;
}

/// M32 marker: UI uses the generated API client only (03-hld-modules §2 M32).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait Ui: Send + Sync {}

/// M33 marker: compose, images, site config, pg init (03-hld-modules §2 M33).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait Deploy: Send + Sync {}

/// M34 marker: promote, WAL archive, model-check (03-hld-modules §2 M34).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait Ops: Send + Sync {}

/// M35 port: latency, RSS, AI cost (03-hld-modules §2 M35).
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait Metrics: Send + Sync {
    /// Records a latency row (03-hld-modules §2 M35; sql/0013 `metric_latency`).
    async fn latency(&self, row: LatencyRow) -> Result<(), Error>;
    /// Records a process RSS sample (03-hld-modules §2 M35; sql/0013 `metric_rss`).
    async fn rss(&self, process: String, rss_bytes: i64) -> Result<(), Error>;
    /// Records an AI attempt and its cost (03-hld-modules §2 M35; sql/0013 `ai_attempt`).
    async fn ai_cost(&self, row: AiAttemptRow) -> Result<(), Error>;
}

/// M36 marker: golden WA replay, latency t0-t7, cross-OS (03-hld-modules §2 M36).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait E2e: Send + Sync {}
