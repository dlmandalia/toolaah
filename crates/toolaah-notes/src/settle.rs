//! U2.27 M38 SettleService: the qty-cut settle confirm, the C-2 new ask, events + LKS Delivery
//! outbox, and the canonical lock-order checker (FR-126, FR-128; 04-lld/05-delta-v027-txn.md).
//!
//! - [`Settle::confirm_in`] runs txn §2 steps 1-10 in one `Tx`, fenced by the **answer** claim:
//!   `msg_claim` -> `trade` -> already-settled check -> F6 -> `allocation` (M09 `cut_qty` through
//!   [`Cutter`]) -> `series` -> `settlement` -> `note` + `note_number` (U2.26 `Notes::issue`) ->
//!   ask CAS -> claim DONE -> head (C-1: RT1 lock, chain in the app, RT2 events + head + outbox).
//! - An F6 version mismatch rolls the settle back (no number) and runs the C-2 txn (txn §4):
//!   fence -> Q `series` -> old ask OPEN->EXPIRED -> new `settle_prem` ask.
//! - Work before BEGIN (F10): the answer is parsed and `calc::settle` runs in a sync scope. Inside
//!   the txn only store/port calls are awaited; the LKS post is an outbox row sent after COMMIT.
//!
//! Storage goes through [`SettleStore`] and U2.26's [`NoteStore`], always in the caller's txn,
//! one method per statement. The Postgres impls are `store::PgSettleStore` / `PgNoteStore`, the
//! [`Cutter`] is `store::TradeCutter` over M09 `PgCutStore`, and the hash rule is
//! `store::ledger_event_hash` (M02 `event_hash_v1`); core-bin wires them (CR-122).
//! M38 does not call M08 (B6, FR-129).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use toolaah_ports::{
    AskRef, Clock, Db, Error, ErrorCode, FieldErr, NewEvent, Note, NoteId, QtyCut, Settings,
    SettleService, Settlement, SettlementId, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{AskId, EventSeq, Money, PartyId, Qty, TradeId, TypesError, Version};

use crate::calc::{Direction, SettleCalc, SideRate, settle};
use crate::note::{IssueRequest, Issued, NoteStore, Notes, SeriesRow, fy_label, resolve_issuer};

/// Canonical lock order, ADR-017 F8 / ADR-020 §6 (txn §1). Same-table rows go in ascending id.
pub const LOCK_ORDER: [&str; 26] = [
    "msg_claim",
    "booking_post",
    "trade",
    "receipt",
    "bar",
    "allocation",
    "delivery_net",
    "excess_entry",
    "doc",
    "doc_version",
    "invoice",
    "invoice_bar",
    "invoice_line",
    "invoice_bind_prompt",
    "series",
    "do_number",
    "settlement",
    "note",
    "note_number",
    "invoice_adjust",
    "ask",
    "banner",
    "outbox",
    "party",
    "setting",
    "ledger_head",
];

/// How a row lock is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockKind {
    /// `SELECT .. FOR UPDATE`.
    ForUpdate,
    /// `SELECT .. FOR SHARE`.
    Share,
    /// `UPDATE` of the row (a CAS included).
    Update,
    /// `INSERT` of a new row.
    Insert,
}

/// One row lock taken inside a txn: table, row id and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockStep {
    /// A [`LOCK_ORDER`] table name.
    pub table: &'static str,
    /// The row id (same-table rows must ascend).
    pub id: i64,
    /// How the lock is taken.
    pub kind: LockKind,
}

impl LockStep {
    /// Builds one step.
    pub const fn new(table: &'static str, id: i64, kind: LockKind) -> LockStep {
        LockStep { table, id, kind }
    }
}

/// Checks one txn's lock steps against [`LOCK_ORDER`]: every new row lock must come after the
/// previous one in the list, and same-table rows in ascending id. Taking a row that is already
/// held again (claim DONE, the series re-lock in `issue`) is a no-op. Any step backwards, or a
/// table not in the list, is an error naming the step.
pub fn check_lock_order(steps: &[LockStep]) -> Result<(), String> {
    let mut held: Vec<(&str, i64)> = Vec::new();
    let mut last: Option<(usize, &LockStep)> = None;
    for (i, step) in steps.iter().enumerate() {
        if held.contains(&(step.table, step.id)) {
            continue;
        }
        let rank = LOCK_ORDER
            .iter()
            .position(|t| *t == step.table)
            .ok_or_else(|| format!("step {i}: {} is not in the lock order", step.table))?;
        if let Some((prev_rank, prev)) = last
            && (rank < prev_rank || (rank == prev_rank && step.id < prev.id))
        {
            return Err(format!(
                "step {i}: {} {} is locked after {} {}",
                step.table, step.id, prev.table, prev.id
            ));
        }
        last = Some((rank, step));
        held.push((step.table, step.id));
    }
    Ok(())
}

/// [`check_lock_order`] plus the C-2 rule (txn §4): every new `ask` insert comes after a `series`
/// lock and after the old ask's CAS (an `ask` update). A C-2 that leaves the old ask OPEN fails.
pub fn check_new_ask_order(steps: &[LockStep]) -> Result<(), String> {
    check_lock_order(steps)?;
    let mut series = false;
    let mut cas = false;
    for (i, step) in steps.iter().enumerate() {
        match (step.table, step.kind) {
            ("series", _) => series = true,
            ("ask", LockKind::Update) => cas = true,
            ("ask", LockKind::Insert) if !series => {
                return Err(format!("step {i}: new ask before the series lock"));
            }
            ("ask", LockKind::Insert) if !cas => {
                return Err(format!("step {i}: new ask while the old ask is still OPEN"));
            }
            _ => {}
        }
    }
    Ok(())
}

/// `msg_claim.state` (sql/0011).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimState {
    /// `IN_PROGRESS`: the claim is live and fences this attempt.
    InProgress,
    /// `DONE`: the first result is stored.
    Done,
    /// `FAILED`.
    Failed,
}

/// The answer claim under `msg_claim FOR UPDATE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClaimRow {
    /// `attempt_id`: the fence token.
    pub attempt_id: i32,
    /// `state`.
    pub state: ClaimState,
}

/// `ask.state` (sql/0005).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskState {
    /// `OPEN`.
    Open,
    /// `ANSWERED`.
    Answered,
    /// `EXPIRED`.
    Expired,
}

/// The trade fields a settle reads (sql/0003 `trade`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeRow {
    /// `version` (F6).
    pub version: Version,
    /// `qty`: the booked qty still open, 1e-4 base unit.
    pub qty: Qty,
    /// `party_id`.
    pub party: PartyId,
    /// `serial` (FR-127 booking serial).
    pub booking_serial: i32,
    /// Sell net: booked MCX + sell premium, paise per kg (FR-126).
    pub sell_net: Money,
}

/// The `settle_prem` ask payload (notes §2): trade id, `trade.version`, qty, sq-off MCX, cut msg
/// id and sender X, plus what the calc and note need from the trade at ask time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutAsk {
    /// Trade being cut.
    pub trade: TradeId,
    /// `trade.version` the cut was asked against (F6).
    pub trade_version: Version,
    /// The trade's party (FR-127).
    pub party: PartyId,
    /// The trade's serial (FR-127).
    pub booking_serial: i32,
    /// Qty to cut, 1e-4 base unit.
    pub qty: Qty,
    /// Sell net at ask time, paise per kg; F6 guarantees it is unchanged at confirm.
    pub sell_net: Money,
    /// Sq-off MCX rate, paise per kg; `None` when the cut did not give one.
    pub sqoff_mcx: Option<Money>,
    /// WA message id of the cut; `None` for a UI cut (data only).
    pub cut_msg_id: Option<String>,
    /// X: the sender of the qty-cut message, mentioned in the LKS Delivery post (FR-128).
    pub cut_sender: String,
    /// The group the ask is asked in.
    pub chat_jid: String,
}

/// A 32-byte event hash (`event.hash`, `event.prev_hash`, `ledger_head.last_hash`).
pub type Hash32 = [u8; 32];

/// The `ledger_head` row: `last_seq`, `last_hash` (sql/0010).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// `last_seq`.
    pub seq: EventSeq,
    /// `last_hash`.
    pub hash: Hash32,
}

/// An event chained in the app between the C-1 round trips (txn §3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainedEvent {
    /// `seq`.
    pub seq: EventSeq,
    /// `prev_hash`.
    pub prev_hash: Hash32,
    /// The event columns.
    pub event: NewEvent,
    /// `hash` = hash rule(`prev_hash`, `seq`, `event`).
    pub hash: Hash32,
}

/// The LKS Delivery post written as an outbox row in the head step; sent after COMMIT (FR-128).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryPost {
    /// LKS Delivery `chat_jid`.
    pub chat_jid: String,
    /// `[X]`: the qty-cut sender, never the premium confirmer.
    pub mentions: Vec<String>,
    /// The settlement posted.
    pub settlement: SettlementId,
    /// Its note, `None` when diff = 0.
    pub note: Option<NoteId>,
}

/// Statements the settle runs. Reads without `tx` run before BEGIN or outside any txn; the rest
/// run inside the caller's `tx`.
pub trait SettleStore: Send + Sync {
    /// The `settle_prem` ask payload, no lock: `SELECT payload FROM ask WHERE id = $1 AND kind =
    /// 'settle_prem'`; `None` when there is no such ask.
    fn ask_get(&self, ask: AskId) -> impl Future<Output = Result<Option<CutAsk>, Error>> + Send;
    /// The trade, no lock (qty-cut ask time): `SELECT .. FROM trade WHERE id = $1`.
    fn trade_get(
        &self,
        trade: TradeId,
    ) -> impl Future<Output = Result<Option<TradeRow>, Error>> + Send;
    /// `SELECT * FROM settlement WHERE id = $1`.
    fn settlement_get(
        &self,
        id: SettlementId,
    ) -> impl Future<Output = Result<Option<Settlement>, Error>> + Send;
    /// `SELECT * FROM settlement ORDER BY id`.
    fn settlement_list(&self) -> impl Future<Output = Result<Vec<Settlement>, Error>> + Send;
    /// Fence: `SELECT attempt_id, state FROM msg_claim WHERE key = $1 FOR UPDATE`.
    fn claim_lock(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &str,
    ) -> impl Future<Output = Result<Option<ClaimRow>, Error>> + Send;
    /// `SELECT .. FROM trade WHERE id = $1 FOR UPDATE`.
    fn trade_lock(
        &self,
        tx: &mut Box<dyn Tx>,
        trade: TradeId,
    ) -> impl Future<Output = Result<Option<TradeRow>, Error>> + Send;
    /// Already settled, no lock: the settlement with `ask_id = $1` and its ISSUED note.
    fn stored(
        &self,
        tx: &mut Box<dyn Tx>,
        ask: AskId,
    ) -> impl Future<Output = Result<Option<(Settlement, Option<Note>)>, Error>> + Send;
    /// `SELECT state FROM ask WHERE id = $1`, no lock (the CAS is the write).
    fn ask_state(
        &self,
        tx: &mut Box<dyn Tx>,
        ask: AskId,
    ) -> impl Future<Output = Result<Option<AskState>, Error>> + Send;
    /// `INSERT INTO settlement (..) VALUES (..) RETURNING id`; `settlement.id` is ignored. 23505 on
    /// `(settle_dup_key, dup_ord)` is 2009 `SETTLE_DUP_HELD`.
    fn settlement_insert(
        &self,
        tx: &mut Box<dyn Tx>,
        settlement: &Settlement,
    ) -> impl Future<Output = Result<SettlementId, Error>> + Send;
    /// Ask CAS: `UPDATE ask SET state = 'ANSWERED' WHERE id = $1 AND state = 'OPEN'`; row count.
    fn ask_answer(
        &self,
        tx: &mut Box<dyn Tx>,
        ask: AskId,
    ) -> impl Future<Output = Result<u64, Error>> + Send;
    /// `UPDATE msg_claim SET state = 'DONE', result = .. WHERE key = $1 AND attempt_id = $2 AND
    /// state = 'IN_PROGRESS'`, the stored result naming `settlement`; row count.
    fn claim_done(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &str,
        attempt_id: i32,
        settlement: SettlementId,
    ) -> impl Future<Output = Result<u64, Error>> + Send;
    /// C-1 RT1: `SELECT last_seq, last_hash FROM ledger_head FOR UPDATE`.
    fn head_lock(&self, tx: &mut Box<dyn Tx>) -> impl Future<Output = Result<Head, Error>> + Send;
    /// C-1 RT2, one statement: insert `events` (unnest), set `ledger_head` to the last one, and
    /// insert the `wa_reply` outbox row for `post`.
    fn head_write(
        &self,
        tx: &mut Box<dyn Tx>,
        events: &[ChainedEvent],
        post: &DeliveryPost,
    ) -> impl Future<Output = Result<(), Error>> + Send;
    /// The Q series of asks (`q_no`): upsert, then `SELECT id, next_no FROM series WHERE kind =
    /// 'Q' FOR UPDATE`. Advanced with [`NoteStore::series_advance`].
    fn ask_series_lock(
        &self,
        tx: &mut Box<dyn Tx>,
    ) -> impl Future<Output = Result<SeriesRow, Error>> + Send;
    /// C-2 CAS: `UPDATE ask SET state = 'EXPIRED' WHERE id = $1 AND state = 'OPEN'`; row count.
    fn ask_expire(
        &self,
        tx: &mut Box<dyn Tx>,
        ask: AskId,
    ) -> impl Future<Output = Result<u64, Error>> + Send;
    /// `INSERT INTO ask (kind, q_no, chat_jid, payload, state) VALUES ('settle_prem', $1, ..,
    /// 'OPEN') RETURNING id`.
    fn ask_insert(
        &self,
        tx: &mut Box<dyn Tx>,
        q_no: &str,
        ask: &CutAsk,
    ) -> impl Future<Output = Result<AskId, Error>> + Send;
}

/// M09 `cut_qty` (U2.30) in the caller's txn: allocation rows `FOR UPDATE` in id order, the
/// set-based qty-down (<= 32 rows), refused below `delivered_peti` with 2005 before any write.
/// Returns the trade's qty left open. The wiring impl calls `toolaah_trade::cut_qty::cut_qty`.
pub trait Cutter: Send + Sync {
    /// Lowers `trade.qty` by `qty`.
    fn cut(
        &self,
        tx: &mut Box<dyn Tx>,
        trade: TradeId,
        qty: Qty,
    ) -> impl Future<Output = Result<Qty, Error>> + Send;
}

/// The two WA groups the settle uses (FR-60).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettleConfig {
    /// LKS Bullion `chat_jid`: where `settle_prem` asks are asked (FR-126).
    pub bullion_jid: String,
    /// LKS Delivery `chat_jid`: where the settlement is posted (FR-128).
    pub delivery_jid: String,
}

/// The shared ports the settle uses.
pub struct SettlePorts {
    /// M01 transactions.
    pub db: Arc<dyn Db>,
    /// M04 Settings (issuer and series seed, read only).
    pub settings: Arc<dyn Settings>,
    /// Clock: `today_ist` for the FY and settlement date, `now_utc` for `at`.
    pub clock: Arc<dyn Clock>,
}

/// Result of a confirm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Confirmed {
    /// This answer settled the ask; the note is `None` when the amount is 0.
    Settled(Settlement, Option<Note>),
    /// The ask was already settled: the stored result, nothing written.
    Stored(Settlement, Option<Note>),
    /// F6 mismatch: the settle rolled back and this new ask replaces the old one (C-2).
    NewAsk(AskRef),
}

/// The M38 settle over its stores; implements the `SettleService` port.
pub struct Settle<S, N, C, H>
where
    S: SettleStore,
    N: NoteStore,
    C: Cutter,
    H: Fn(&Hash32, EventSeq, &NewEvent) -> Result<Hash32, Error> + Send + Sync,
{
    db: Arc<dyn Db>,
    settings: Arc<dyn Settings>,
    clock: Arc<dyn Clock>,
    notes: Notes<N>,
    note_store: N,
    store: S,
    cutter: C,
    hash: H,
    config: SettleConfig,
}

impl<S, N, C, H> Settle<S, N, C, H>
where
    S: SettleStore,
    N: NoteStore + Clone,
    C: Cutter,
    H: Fn(&Hash32, EventSeq, &NewEvent) -> Result<Hash32, Error> + Send + Sync,
{
    /// Builds the settle; `hash` is the ledger's event hash rule over (`prev_hash`, `seq`, event).
    /// It is fallible: an error aborts the confirm before RT2, never a made-up hash.
    pub fn new(
        ports: SettlePorts,
        note_store: N,
        store: S,
        cutter: C,
        hash: H,
        config: SettleConfig,
    ) -> Settle<S, N, C, H> {
        let notes = Notes::new(
            ports.db.clone(),
            ports.settings.clone(),
            ports.clock.clone(),
            note_store.clone(),
        );
        Settle {
            db: ports.db,
            settings: ports.settings,
            clock: ports.clock,
            notes,
            note_store,
            store,
            cutter,
            hash,
            config,
        }
    }

    /// Confirms `ask` with the group's answer: the buyback premium in paise per kg as a JSON
    /// integer. `ctx.msg_id` is the answer claim key (WA answer msg id or UI Idempotency-Key).
    /// Anything that is not a confirmed premium, or a bad cut, is 1001 with 0 writes.
    pub async fn confirm_in(
        &self,
        ctx: &WriteCtx,
        ask: AskId,
        answer: String,
    ) -> Result<Confirmed, Error> {
        // Work before BEGIN (F10): parse, validate and calc in a sync scope.
        let key = ctx
            .msg_id
            .as_deref()
            .ok_or_else(|| validation("msg_id", "the answer claim key is required"))?;
        let premium = confirmed_premium(&answer)?;
        let cut = self.store.ask_get(ask).await?.ok_or_else(ask_not_found)?;
        if cut.qty.e4() <= 0 {
            return Err(validation("qty", "cut qty must be greater than 0"));
        }
        let sqoff = cut
            .sqoff_mcx
            .ok_or_else(|| validation("sqoff_mcx_paise", "sq-off MCX is required"))?;
        let calc = settle(
            cut.qty,
            SideRate {
                mcx: cut.sell_net,
                prem: Money::from_paise(0),
            },
            SideRate {
                mcx: sqoff,
                prem: premium,
            },
        )
        .map_err(overflow)?;
        let today = self.clock.today_ist();
        let fy = fy_label(today);

        let mut tx = self.db.tx().await?;
        // 1. Fence: the answer claim.
        let claim = self
            .store
            .claim_lock(&mut tx, key)
            .await?
            .ok_or_else(lease_lost)?;
        if claim.state == ClaimState::Failed {
            return Err(lease_lost());
        }
        // 2. Trade lock.
        let trade = self
            .store
            .trade_lock(&mut tx, cut.trade)
            .await?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "no such trade"))?;
        // 3. Already settled or not OPEN: roll back, stored result, no new ask (R2-1).
        if let Some((settlement, note)) = self.store.stored(&mut tx, ask).await? {
            return Ok(Confirmed::Stored(settlement, note));
        }
        if claim.state != ClaimState::InProgress {
            return Err(lease_lost());
        }
        match self.store.ask_state(&mut tx, ask).await? {
            Some(AskState::Open) => {}
            Some(_) => return Err(Error::new(ErrorCode::AskCasFailed, "ask is not OPEN")),
            None => return Err(ask_not_found()),
        }
        // Only then F6: a version mismatch rolls back and asks again (C-2).
        if trade.version != cut.trade_version {
            drop(tx);
            let next = self
                .new_ask(key, claim.attempt_id, ask, &cut, &trade)
                .await?;
            return Ok(Confirmed::NewAsk(next));
        }
        if cut.qty > trade.qty {
            return Err(validation("qty", "cut qty is more than the open qty"));
        }
        // 4. Allocation lock + set-based qty-down (M09).
        let qty_left = self.cutter.cut(&mut tx, cut.trade, cut.qty).await?;
        // 5. Settings seed read (no lock), then the CN/DN series upsert + lock; none when amount = 0.
        let kind = note_kind(&calc);
        if let Some(kind) = kind {
            let issuer =
                resolve_issuer(&self.note_store, &mut tx, self.settings.as_ref(), cut.trade)
                    .await?;
            let seed_next = self.notes.seed_next(issuer, &fy, kind)?;
            self.note_store
                .series_lock(&mut tx, issuer, kind, &fy, seed_next)
                .await?;
        }
        // 6. Settlement insert.
        let mut settlement = Settlement {
            id: SettlementId::new(0),
            trade_id: cut.trade,
            ask_id: ask,
            cut_msg_id: cut.cut_msg_id.clone(),
            qty: cut.qty,
            sell_net: calc.sell_net,
            buyback_net: calc.buyback_net,
            diff_per_kg: calc.diff_per_unit,
            sqoff_mcx: sqoff,
            amount_rupee: calc.amount.paise() / 100,
            trade_version: cut.trade_version,
            settle_dup_key: settle_dup_key(&cut, premium),
            dup_ord: 0,
            today_ist: today,
            at: self.clock.now_utc(),
        };
        settlement.id = self.store.settlement_insert(&mut tx, &settlement).await?;
        // 7. Note + number, ISSUED, only when the amount is not 0 (the series is already held).
        let note = match kind {
            Some(_) => {
                let req = IssueRequest {
                    settlement_id: Some(settlement.id),
                    trade: cut.trade,
                    party: trade.party,
                    booking_serial: trade.booking_serial,
                    reason: None,
                    qty: cut.qty,
                    booked_mcx: calc.sell_net,
                    sqoff_mcx: calc.buyback_net,
                    diff_per_kg: calc.diff_per_unit,
                    amount: exact_paise(&calc)?,
                    source: ctx.source,
                };
                match self.notes.issue(&mut tx, &req).await? {
                    Issued::Note(record) => Some(record.note),
                    Issued::NoNote => None,
                }
            }
            None => None,
        };
        // 8. Ask CAS OPEN -> ANSWERED.
        if self.store.ask_answer(&mut tx, ask).await? == 0 {
            return Err(Error::new(ErrorCode::AskCasFailed, "ask is no longer OPEN"));
        }
        // 9. This txn writes no setting, so no setting lock (G5). Claim DONE before the head.
        if self
            .store
            .claim_done(&mut tx, key, claim.attempt_id, settlement.id)
            .await?
            == 0
        {
            return Err(lease_lost());
        }
        // 10. Head, C-1: RT1 lock, chain in the app, RT2 events + head + outbox; then COMMIT.
        let mut events = vec![settled_event(ctx, &settlement, qty_left)];
        if let Some(n) = &note {
            events.push(issued_event(ctx, settlement.at, n));
        }
        let post = DeliveryPost {
            chat_jid: self.config.delivery_jid.clone(),
            mentions: vec![cut.cut_sender.clone()],
            settlement: settlement.id,
            note: note.as_ref().map(|n| n.id),
        };
        let head = self.store.head_lock(&mut tx).await?;
        let chained = self.chain(head, events)?;
        self.store.head_write(&mut tx, &chained, &post).await?;
        tx.commit().await?;
        Ok(Confirmed::Settled(settlement, note))
    }

    /// C-2 (txn §4), own short txn: fence (same answer claim) -> Q series -> CAS the old ask
    /// OPEN -> EXPIRED (0 rows: 2010, no new ask) -> new `settle_prem` ask at the current version.
    async fn new_ask(
        &self,
        key: &str,
        attempt_id: i32,
        old: AskId,
        cut: &CutAsk,
        trade: &TradeRow,
    ) -> Result<AskRef, Error> {
        let mut tx = self.db.tx().await?;
        match self.store.claim_lock(&mut tx, key).await? {
            Some(c) if c.state == ClaimState::InProgress && c.attempt_id == attempt_id => {}
            _ => return Err(lease_lost()),
        }
        let q = self.store.ask_series_lock(&mut tx).await?;
        if self.store.ask_expire(&mut tx, old).await? == 0 {
            return Err(Error::new(
                ErrorCode::AskCasFailed,
                "old ask is no longer OPEN",
            ));
        }
        let next = CutAsk {
            trade_version: trade.version,
            party: trade.party,
            booking_serial: trade.booking_serial,
            sell_net: trade.sell_net,
            ..cut.clone()
        };
        let q_no = q_label(q.next_no);
        let id = self.store.ask_insert(&mut tx, &q_no, &next).await?;
        self.note_store
            .series_advance(&mut tx, q.id, q.next_no)
            .await?;
        tx.commit().await?;
        Ok(AskRef::new(id, q_no))
    }

    /// Opens the `settle_prem` ask only (FR-5): Q series lock, ask insert, series advance. The
    /// cut sender X is `ctx.actor` and the cut msg id is `ctx.msg_id`.
    async fn open_ask(
        &self,
        ctx: &WriteCtx,
        trade: TradeId,
        expected: Option<Version>,
        cut: QtyCut,
    ) -> Result<AskRef, Error> {
        if cut.qty.e4() <= 0 {
            return Err(validation("qty", "cut qty must be greater than 0"));
        }
        if cut.sqoff_mcx_paise.paise() <= 0 {
            return Err(validation("sqoff_mcx_paise", "sq-off MCX is required"));
        }
        let row = self
            .store
            .trade_get(trade)
            .await?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "no such trade"))?;
        if expected.is_some_and(|v| v != row.version) {
            return Err(Error::new(
                ErrorCode::VersionStale,
                "trade version is stale",
            ));
        }
        if cut.qty > row.qty {
            return Err(validation("qty", "cut qty is more than the open qty"));
        }
        let ask = CutAsk {
            trade,
            trade_version: row.version,
            party: row.party,
            booking_serial: row.booking_serial,
            qty: cut.qty,
            sell_net: row.sell_net,
            sqoff_mcx: Some(cut.sqoff_mcx_paise),
            cut_msg_id: ctx.msg_id.clone(),
            cut_sender: ctx.actor.clone(),
            chat_jid: self.config.bullion_jid.clone(),
        };
        let mut tx = self.db.tx().await?;
        let q = self.store.ask_series_lock(&mut tx).await?;
        let q_no = q_label(q.next_no);
        let id = self.store.ask_insert(&mut tx, &q_no, &ask).await?;
        self.note_store
            .series_advance(&mut tx, q.id, q.next_no)
            .await?;
        tx.commit().await?;
        Ok(AskRef::new(id, q_no))
    }

    /// Chains `events` after `head` with the injected hash rule (pure, between RT1 and RT2).
    fn chain(&self, head: Head, events: Vec<NewEvent>) -> Result<Vec<ChainedEvent>, Error> {
        let mut prev = head;
        let mut out = Vec::with_capacity(events.len());
        for event in events {
            let seq = prev
                .seq
                .get()
                .checked_add(1)
                .map(EventSeq::new)
                .ok_or_else(|| Error::new(ErrorCode::Internal, "event seq overflow"))?;
            let hash = (self.hash)(&prev.hash, seq, &event)?;
            out.push(ChainedEvent {
                seq,
                prev_hash: prev.hash,
                event,
                hash,
            });
            prev = Head { seq, hash };
        }
        Ok(out)
    }
}

/// The confirmed buyback premium: a JSON integer, paise per kg. Anything else (empty, `null`,
/// text, a fraction) is not a confirm: 1001, nothing written (FR-126).
fn confirmed_premium(answer: &str) -> Result<Money, Error> {
    let text = answer.trim();
    let digits = text.strip_prefix('-').unwrap_or(text);
    let json_int = !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'));
    let not_confirmed = || {
        validation(
            "answer",
            "buyback premium not confirmed: the answer must be a JSON integer, paise per kg",
        )
    };
    if !json_int {
        return Err(not_confirmed());
    }
    text.parse::<i64>()
        .map(Money::from_paise)
        .map_err(|_| not_confirmed())
}

fn note_kind(calc: &SettleCalc) -> Option<toolaah_ports::NoteKind> {
    match calc.direction {
        Direction::Receivable => Some(toolaah_ports::NoteKind::Dn),
        Direction::Payable => Some(toolaah_ports::NoteKind::Cn),
        Direction::NoNote => None,
    }
}

/// The exact amount in whole paise, sub-paise truncated toward zero. Truncation never crosses
/// the 50-paise boundary, so `Notes::issue` rounds it to the same rupee as `calc` (FR-45).
fn exact_paise(calc: &SettleCalc) -> Result<Money, Error> {
    calc.exact
        .numer()
        .checked_div(calc.exact.denom())
        .and_then(|p| i64::try_from(p).ok())
        .map(Money::from_paise)
        .ok_or_else(|| Error::new(ErrorCode::Internal, "settle amount overflows"))
}

/// `settle_dup_key`: trade, `trade.version`, qty, sq-off MCX and premium, big-endian (F7).
fn settle_dup_key(cut: &CutAsk, premium: Money) -> Vec<u8> {
    let mut key = Vec::with_capacity(36);
    key.extend_from_slice(&cut.trade.get().to_be_bytes());
    key.extend_from_slice(&cut.trade_version.get().to_be_bytes());
    key.extend_from_slice(&cut.qty.e4().to_be_bytes());
    let sqoff = cut.sqoff_mcx.map_or(0, Money::paise);
    key.extend_from_slice(&sqoff.to_be_bytes());
    key.extend_from_slice(&premium.paise().to_be_bytes());
    key
}

/// `Q-nnn` from the Q series number.
fn q_label(n: i32) -> String {
    format!("Q-{n:03}")
}

fn settled_event(ctx: &WriteCtx, s: &Settlement, qty_left: Qty) -> NewEvent {
    let mut e = NewEvent::new(
        s.at,
        ctx.actor.clone(),
        ctx.source,
        "settlement.settled",
        "settlement",
        s.id.get().to_string(),
        Version::INITIAL,
    );
    e.msg_id = ctx.msg_id.clone();
    e.after = Some(format!(
        "{{\"trade_id\":{},\"ask_id\":{},\"qty\":{},\"diff_paise_per_kg\":{},\"amount_rupee\":{},\"trade_version\":{},\"trade_qty_left\":{}}}",
        s.trade_id.get(),
        s.ask_id.get(),
        s.qty.e4(),
        s.diff_per_kg.paise(),
        s.amount_rupee,
        s.trade_version.get(),
        qty_left.e4()
    ));
    e
}

fn issued_event(ctx: &WriteCtx, at: UtcTime, n: &Note) -> NewEvent {
    let kind = match n.kind {
        toolaah_ports::NoteKind::Cn => "CN",
        toolaah_ports::NoteKind::Dn => "DN",
    };
    let mut e = NewEvent::new(
        at,
        ctx.actor.clone(),
        ctx.source,
        "note.issued",
        "note",
        n.id.get().to_string(),
        n.version,
    );
    e.msg_id = ctx.msg_id.clone();
    let settlement = n.settlement_id.map_or(0, SettlementId::get);
    e.after = Some(format!(
        "{{\"settlement_id\":{settlement},\"kind\":\"{kind}\",\"amount_rupee\":{},\"issuer_id\":{}}}",
        n.amount_rupee,
        n.issuer.get()
    ));
    e
}

fn validation(path: &'static str, rule: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, rule);
    e.fields.push(FieldErr::new(path, rule));
    e
}

fn lease_lost() -> Error {
    Error::new(
        ErrorCode::ClaimLeaseLost,
        "the answer claim is not live for this attempt",
    )
}

fn ask_not_found() -> Error {
    Error::new(ErrorCode::NotFound, "no such settle_prem ask")
}

fn overflow(_: TypesError) -> Error {
    Error::new(ErrorCode::Internal, "settle amount overflows")
}

type PortFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

/// The M38 port; written out by hand because this crate has no `async-trait` dependency.
impl<S, N, C, H> SettleService for Settle<S, N, C, H>
where
    S: SettleStore,
    N: NoteStore + Clone,
    C: Cutter,
    H: Fn(&Hash32, EventSeq, &NewEvent) -> Result<Hash32, Error> + Send + Sync,
{
    fn qty_cut<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        trade: TradeId,
        expected: Option<Version>,
        cut: QtyCut,
    ) -> PortFut<'async_trait, AskRef>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.open_ask(ctx, trade, expected, cut))
    }

    /// A C-2 new ask comes back as 2001 `VERSION_STALE` with `ask_id` set (F6).
    fn confirm<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        ask: AskId,
        answer: String,
    ) -> PortFut<'async_trait, (Settlement, Option<Note>)>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            match self.confirm_in(ctx, ask, answer).await? {
                Confirmed::Settled(s, n) | Confirmed::Stored(s, n) => Ok((s, n)),
                Confirmed::NewAsk(next) => {
                    let mut e = Error::new(
                        ErrorCode::VersionStale,
                        "trade changed since the ask; a new settle_prem ask is open",
                    );
                    e.ask_id = Some(next.id);
                    Err(e)
                }
            }
        })
    }

    fn settlement_get<'life0, 'async_trait>(
        &'life0 self,
        id: SettlementId,
    ) -> PortFut<'async_trait, Settlement>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            self.store
                .settlement_get(id)
                .await?
                .ok_or_else(|| Error::new(ErrorCode::NotFound, "no such settlement"))
        })
    }

    fn settlement_list<'life0, 'async_trait>(&'life0 self) -> PortFut<'async_trait, Vec<Settlement>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.store.settlement_list())
    }
}
