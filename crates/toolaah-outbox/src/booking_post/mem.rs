//! `MemBookingPostStore`: `BookingPostStore` in memory, for tests. It mirrors the DB guards the
//! txns rely on: T1 (outbox insert), T2 (outbox edges), T3 (booking_post edges), T4 (trade parent
//! POSTED), T5 and the unique indexes (23505 as `None`), so a txn bug shows up as `Guard`.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use toolaah_clock::{Clock, IstDate, UtcTime};
use toolaah_ports::ErrorCode;
use toolaah_types::{AskId, OutboxId, TradeId, Version};

use super::{
    AckKind, AlertKind, BookingPost, BookingPostError, BookingPostId, BookingPostStore, BpPatch,
    BpResult, BpState, NewBookingPost, NewOutbox, OutboxRow, OutboxState,
};

/// One `trade` row, reduced to the columns the txns touch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeRow {
    pub id: TradeId,
    pub booking_post_id: Option<BookingPostId>,
    pub trade_day: IstDate,
    pub dup_key: Vec<u8>,
    pub dup_seq: u32,
}

/// `ask.state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskState {
    Open,
    Answered,
    Expired,
}

/// One `ask` row about a booking post.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskRow {
    pub id: AskId,
    pub booking_post_id: Option<BookingPostId>,
    pub state: AskState,
}

/// One `booking_alert` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertRow {
    pub booking_post_id: BookingPostId,
    pub kind: AlertKind,
    pub at: UtcTime,
    pub retired_at: Option<UtcTime>,
}

/// One FR-88 group note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRow {
    pub booking_post_id: BookingPostId,
    pub text: String,
}

/// One FR-2 event of a `booking_post` insert or edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BpEvent {
    pub booking_post_id: BookingPostId,
    pub from: Option<BpState>,
    pub to: BpState,
    pub version: Version,
}

/// Everything the store holds; `snapshot` returns a copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemData {
    pub booking_posts: Vec<BookingPost>,
    pub outbox: Vec<OutboxRow>,
    pub trades: Vec<TradeRow>,
    pub asks: Vec<AskRow>,
    pub alerts: Vec<AlertRow>,
    pub notes: Vec<NoteRow>,
    pub events: Vec<BpEvent>,
    /// Trades that went through the allocation and series steps.
    pub allocated: Vec<TradeId>,
    /// `ledger_head` steps run.
    pub ledger_steps: u64,
    /// `lks_jid_allowlist` versions, newest last.
    pub allowlist: Vec<Vec<String>>,
    pub bullion_jid: String,
    pub presend_classes: Vec<String>,
    /// `pg_trigger` `(tgname, tgenabled)`.
    pub triggers: Vec<(String, char)>,
    next_id: i64,
}

/// The LKS group JID the default allowlist pins as `fr60_bullion_jid`.
pub const BULLION_JID: &str = "120363000000000001@g.us";

impl Default for MemData {
    /// Empty tables, `local_log` seeded in `gowa_presend_class`, the bullion JID allowlisted and
    /// every guard trigger enabled (`'O'`).
    fn default() -> MemData {
        MemData {
            booking_posts: Vec::new(),
            outbox: Vec::new(),
            trades: Vec::new(),
            asks: Vec::new(),
            alerts: Vec::new(),
            notes: Vec::new(),
            events: Vec::new(),
            allocated: Vec::new(),
            ledger_steps: 0,
            allowlist: vec![vec![BULLION_JID.to_owned()]],
            bullion_jid: BULLION_JID.to_owned(),
            presend_classes: vec!["local_log".to_owned()],
            triggers: super::GUARD_TRIGGERS
                .iter()
                .map(|n| ((*n).to_owned(), 'O'))
                .collect(),
            next_id: 1,
        }
    }
}

impl MemData {
    fn id(&mut self) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn bp(&self, id: BookingPostId) -> Option<&BookingPost> {
        self.booking_posts.iter().find(|b| b.id == id)
    }

    /// Inserts a trade outside any booking post (for `dup_key` conflicts).
    pub fn seed_trade(&mut self, dup_key: &[u8], dup_seq: u32, trade_day: IstDate) -> TradeId {
        let id = TradeId::new(self.id());
        self.trades.push(TradeRow {
            id,
            booking_post_id: None,
            trade_day,
            dup_key: dup_key.to_vec(),
            dup_seq,
        });
        id
    }

    /// Moves outbox row `id` to `CLAIMED` until `until`, as the U2.44 handoff does.
    pub fn hand_out(&mut self, id: OutboxId, until: UtcTime) -> bool {
        match self.outbox.iter_mut().find(|r| r.id == id) {
            Some(row) if row.state == OutboxState::New => {
                row.state = OutboxState::Claimed;
                row.claim_until = Some(until);
                true
            }
            _ => false,
        }
    }
}

/// Test knobs; not part of the snapshot.
#[derive(Clone, Copy, Debug, Default)]
struct Knobs {
    /// Signed offset of `txn_now` from the clock at BEGIN, in microseconds.
    skew_micros: i64,
    f6_conflict: bool,
    fail_alerts: bool,
    trade_unique_violation: bool,
}

/// Txn handle of the fake: a private copy of the data, published on `commit`.
#[derive(Debug)]
pub struct MemTxn {
    data: MemData,
    now: UtcTime,
    savepoints: Vec<(&'static str, MemData)>,
}

/// In-memory `BookingPostStore` over a `Clock`; single writer per commit.
pub struct MemBookingPostStore {
    clock: Arc<dyn Clock>,
    data: Mutex<MemData>,
    knobs: Mutex<Knobs>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn shift(t: UtcTime, micros: i64) -> UtcTime {
    UtcTime::from_unix_micros(t.unix_micros().saturating_add(micros))
}

fn guard(name: &'static str) -> BookingPostError {
    BookingPostError::Guard(name)
}

impl MemBookingPostStore {
    /// Empty store (see `MemData::default`) on `clock`.
    pub fn new(clock: Arc<dyn Clock>) -> MemBookingPostStore {
        MemBookingPostStore {
            clock,
            data: Mutex::new(MemData::default()),
            knobs: Mutex::new(Knobs::default()),
        }
    }

    /// A copy of the committed data.
    pub fn snapshot(&self) -> MemData {
        lock(&self.data).clone()
    }

    /// Changes the committed data directly (test setup).
    pub fn edit<R>(&self, f: impl FnOnce(&mut MemData) -> R) -> R {
        f(&mut lock(&self.data))
    }

    /// `txn_now = clock + skew` at BEGIN; a negative skew makes `clock_timestamp` run ahead.
    pub fn set_txn_skew_micros(&self, micros: i64) {
        lock(&self.knobs).skew_micros = micros;
    }

    /// The F6 predicate `conflict` reports (payload or version changed since confirm).
    pub fn set_f6_conflict(&self, on: bool) {
        lock(&self.knobs).f6_conflict = on;
    }

    /// Makes `raise_alert` fail with 3004.
    pub fn set_fail_alerts(&self, on: bool) {
        lock(&self.knobs).fail_alerts = on;
    }

    /// Makes the next `insert_trade` calls report 23505.
    pub fn set_trade_unique_violation(&self, on: bool) {
        lock(&self.knobs).trade_unique_violation = on;
    }

    fn knobs(&self) -> Knobs {
        *lock(&self.knobs)
    }
}

fn outbox_mut(tx: &mut MemTxn, id: OutboxId) -> Option<&mut OutboxRow> {
    tx.data.outbox.iter_mut().find(|r| r.id == id)
}

/// T3 mirror: edge set, `version + 1`, `attempt_seq` monotonic, `auto_attempts <= 3` and reset only
/// with `manual_resends + 1`, `dup_seq + 1` only on ACKED -> ACKED.
fn check_edge(old: &BookingPost, patch: &BpPatch) -> BpResult<()> {
    if !old.state.edge_allowed(patch.to) {
        return Err(guard("bp_edge"));
    }
    if patch.attempt_seq.is_some_and(|s| s < old.attempt_seq) {
        return Err(guard("bp_edge"));
    }
    if let Some(auto) = patch.auto_attempts {
        let resend = patch.manual_resends == Some(old.manual_resends + 1);
        if auto > 3 || (auto < old.auto_attempts && !(auto == 0 && resend)) {
            return Err(guard("bp_edge"));
        }
    }
    if let Some(seq) = patch.dup_seq {
        let distinct = old.state == BpState::Acked && patch.to == BpState::Acked;
        if seq != old.dup_seq + 1 || !distinct {
            return Err(guard("bp_edge"));
        }
    }
    if patch.to == BpState::Posted && (patch.posted_at.is_none() && old.posted_at.is_none()) {
        return Err(guard("bp_edge"));
    }
    if let Some(ack) = &patch.ack {
        let clerk_ok = ack.acked_by.is_some() && ack.seen_in_group == Some(true);
        let device_ok = ack.outbox_id.is_some();
        match ack.kind {
            AckKind::Clerk if !clerk_ok => return Err(guard("bp_edge")),
            AckKind::Device if !device_ok => return Err(guard("bp_edge")),
            _ => {}
        }
    }
    Ok(())
}

#[async_trait]
impl BookingPostStore for MemBookingPostStore {
    type Txn = MemTxn;

    async fn begin(&self) -> BpResult<MemTxn> {
        let now = shift(self.clock.now_utc(), self.knobs().skew_micros);
        Ok(MemTxn {
            data: self.snapshot(),
            now,
            savepoints: Vec::new(),
        })
    }

    async fn commit(&self, tx: MemTxn) -> BpResult<()> {
        *lock(&self.data) = tx.data;
        Ok(())
    }

    fn txn_now(&self, tx: &MemTxn) -> UtcTime {
        tx.now
    }

    fn clock_timestamp(&self) -> UtcTime {
        self.clock.now_utc()
    }

    async fn savepoint(&self, tx: &mut MemTxn, name: &'static str) -> BpResult<()> {
        tx.savepoints.push((name, tx.data.clone()));
        Ok(())
    }

    async fn rollback_to(&self, tx: &mut MemTxn, name: &'static str) -> BpResult<()> {
        let Some(pos) = tx.savepoints.iter().rposition(|(n, _)| *n == name) else {
            return Err(BookingPostError::Db(ErrorCode::Internal));
        };
        tx.savepoints.truncate(pos + 1);
        if let Some((_, data)) = tx.savepoints.last() {
            tx.data = data.clone();
        }
        Ok(())
    }

    async fn release(&self, tx: &mut MemTxn, name: &'static str) -> BpResult<()> {
        let Some(pos) = tx.savepoints.iter().rposition(|(n, _)| *n == name) else {
            return Err(BookingPostError::Db(ErrorCode::Internal));
        };
        tx.savepoints.truncate(pos);
        Ok(())
    }

    async fn bp_by_idem(&self, tx: &mut MemTxn, idem_key: &str) -> BpResult<Option<BookingPost>> {
        Ok(tx
            .data
            .booking_posts
            .iter()
            .find(|b| b.idem_key == idem_key)
            .cloned())
    }

    async fn bp_by_dup(
        &self,
        tx: &mut MemTxn,
        dup_key: &[u8],
        dup_seq: u32,
    ) -> BpResult<Option<BookingPost>> {
        Ok(tx
            .data
            .booking_posts
            .iter()
            .find(|b| b.dup_key == dup_key && b.dup_seq == dup_seq && b.state != BpState::Dropped)
            .cloned())
    }

    async fn insert_bp(
        &self,
        tx: &mut MemTxn,
        new: NewBookingPost,
    ) -> BpResult<Option<BookingPostId>> {
        let d = &mut tx.data;
        let taken = d.booking_posts.iter().any(|b| {
            b.idem_key == new.idem_key
                || (b.dup_key == new.dup_key && b.dup_seq == 0 && b.state != BpState::Dropped)
        }) || d
            .trades
            .iter()
            .any(|t| t.dup_key == new.dup_key && t.dup_seq == 0);
        if taken {
            return Ok(None);
        }
        let id = BookingPostId::new(d.id());
        d.booking_posts.push(BookingPost {
            id,
            idem_key: new.idem_key,
            dup_key: new.dup_key,
            dup_seq: 0,
            state: BpState::Sending,
            auto_attempts: 0,
            manual_resends: 0,
            attempt_seq: 1,
            chat_jid: new.chat_jid,
            trade_day: new.trade_day,
            payload: new.payload,
            ack_kind: None,
            ack_outbox_id: None,
            acked_by: None,
            ack_at: None,
            seen_in_group: None,
            version: Version::INITIAL,
            created_at: tx.now,
            posted_at: None,
        });
        d.events.push(BpEvent {
            booking_post_id: id,
            from: None,
            to: BpState::Sending,
            version: Version::INITIAL,
        });
        Ok(Some(id))
    }

    async fn lock_bp(&self, tx: &mut MemTxn, id: BookingPostId) -> BpResult<Option<BookingPost>> {
        Ok(tx.data.bp(id).cloned())
    }

    async fn cas(
        &self,
        tx: &mut MemTxn,
        id: BookingPostId,
        from: &[BpState],
        version: Version,
        patch: BpPatch,
    ) -> BpResult<Option<BookingPost>> {
        let Some(row) = tx.data.booking_posts.iter_mut().find(|b| b.id == id) else {
            return Ok(None);
        };
        if !from.contains(&row.state) || row.version != version {
            return Ok(None);
        }
        check_edge(row, &patch)?;
        let next = version
            .next()
            .map_err(|_| BookingPostError::Db(ErrorCode::Internal))?;
        let old = row.state;
        row.state = patch.to;
        row.version = next;
        if let Some(v) = patch.auto_attempts {
            row.auto_attempts = v;
        }
        if let Some(v) = patch.manual_resends {
            row.manual_resends = v;
        }
        if let Some(v) = patch.attempt_seq {
            row.attempt_seq = v;
        }
        if let Some(v) = patch.dup_seq {
            row.dup_seq = v;
        }
        if let Some(ack) = patch.ack {
            row.ack_kind = Some(ack.kind);
            row.ack_outbox_id = ack.outbox_id;
            row.acked_by = ack.acked_by;
            row.ack_at = Some(ack.at);
            row.seen_in_group = ack.seen_in_group;
        }
        if let Some(v) = patch.posted_at {
            row.posted_at = Some(v);
        }
        let updated = row.clone();
        tx.data.events.push(BpEvent {
            booking_post_id: id,
            from: Some(old),
            to: patch.to,
            version: next,
        });
        Ok(Some(updated))
    }

    async fn share_live(&self, tx: &mut MemTxn) -> BpResult<Vec<BookingPostId>> {
        Ok(tx
            .data
            .booking_posts
            .iter()
            .filter(|b| !b.state.is_final())
            .map(|b| b.id)
            .collect())
    }

    async fn outbox_row(&self, tx: &mut MemTxn, id: OutboxId) -> BpResult<Option<OutboxRow>> {
        Ok(tx.data.outbox.iter().find(|r| r.id == id).cloned())
    }

    async fn insert_outbox(&self, tx: &mut MemTxn, new: NewOutbox) -> BpResult<OutboxId> {
        let d = &mut tx.data;
        let Some(parent) = d.bp(new.booking_post_id) else {
            return Err(guard("bp_attempt"));
        };
        if parent.state != BpState::Sending
            || parent.attempt_seq != new.attempt_no
            || parent.idem_key != new.idem_key
        {
            return Err(guard("bp_attempt"));
        }
        let dup_attempt = d
            .outbox
            .iter()
            .any(|r| r.booking_post_id == new.booking_post_id && r.attempt_no == new.attempt_no);
        let live = d.outbox.iter().any(|r| {
            r.idem_key == new.idem_key && matches!(r.state, OutboxState::New | OutboxState::Claimed)
        });
        if dup_attempt || live {
            return Err(guard("uq_outbox"));
        }
        let id = OutboxId::new(d.id());
        d.outbox.push(OutboxRow {
            id,
            booking_post_id: new.booking_post_id,
            attempt_no: new.attempt_no,
            idem_key: new.idem_key,
            state: OutboxState::New,
            not_before: new.not_before,
            claim_until: None,
            created_at: tx.now,
        });
        Ok(id)
    }

    async fn set_outbox(
        &self,
        tx: &mut MemTxn,
        id: OutboxId,
        from: &[OutboxState],
        to: OutboxState,
        claim_until: Option<UtcTime>,
    ) -> BpResult<bool> {
        let Some(row) = outbox_mut(tx, id) else {
            return Ok(false);
        };
        if !from.contains(&row.state) {
            return Ok(false);
        }
        if !row.state.edge_allowed(to) {
            return Err(guard("bp_no_requeue"));
        }
        row.state = to;
        if claim_until.is_some() {
            row.claim_until = claim_until;
        }
        Ok(true)
    }

    async fn retire_live(
        &self,
        tx: &mut MemTxn,
        idem_key: &str,
        except: Option<OutboxId>,
    ) -> BpResult<u64> {
        let mut n = 0;
        for row in tx.data.outbox.iter_mut() {
            let live = matches!(row.state, OutboxState::New | OutboxState::Claimed);
            if row.idem_key == idem_key && live && Some(row.id) != except {
                row.state = OutboxState::Retired;
                n += 1;
            }
        }
        Ok(n)
    }

    async fn expired_claims(&self, tx: &mut MemTxn, before: UtcTime) -> BpResult<Vec<OutboxRow>> {
        Ok(tx
            .data
            .outbox
            .iter()
            .filter(|r| {
                r.state == OutboxState::Claimed && r.claim_until.is_some_and(|c| c < before)
            })
            .cloned()
            .collect())
    }

    async fn unhanded(&self, tx: &mut MemTxn, before: UtcTime) -> BpResult<Vec<OutboxRow>> {
        Ok(tx
            .data
            .outbox
            .iter()
            .filter(|r| r.state == OutboxState::New && r.created_at < before)
            .cloned()
            .collect())
    }

    async fn presend_class(&self, tx: &mut MemTxn, class: &str) -> BpResult<bool> {
        Ok(tx.data.presend_classes.iter().any(|c| c == class))
    }

    async fn conflict(&self, tx: &mut MemTxn, bp: &BookingPost) -> BpResult<bool> {
        let dup = tx.data.trades.iter().any(|t| {
            t.dup_key == bp.dup_key && t.dup_seq == bp.dup_seq && t.booking_post_id != Some(bp.id)
        });
        Ok(dup || self.knobs().f6_conflict)
    }

    async fn trade_of(&self, tx: &mut MemTxn, bp: BookingPostId) -> BpResult<Option<TradeId>> {
        Ok(tx
            .data
            .trades
            .iter()
            .find(|t| t.booking_post_id == Some(bp))
            .map(|t| t.id))
    }

    async fn insert_trade(&self, tx: &mut MemTxn, bp: &BookingPost) -> BpResult<Option<TradeId>> {
        let d = &mut tx.data;
        let Some(parent) = d.bp(bp.id).cloned() else {
            return Err(guard("bp_posted"));
        };
        if parent.state != BpState::Posted || parent.trade_day != bp.trade_day {
            return Err(guard("bp_posted"));
        }
        let taken = d.trades.iter().any(|t| {
            t.booking_post_id == Some(bp.id)
                || (t.dup_key == parent.dup_key && t.dup_seq == parent.dup_seq)
        });
        if taken || self.knobs().trade_unique_violation {
            return Ok(None);
        }
        let row = TradeRow {
            id: TradeId::new(d.id()),
            booking_post_id: Some(bp.id),
            trade_day: parent.trade_day,
            dup_key: parent.dup_key,
            dup_seq: parent.dup_seq,
        };
        let id = row.id;
        d.trades.push(row);
        Ok(Some(id))
    }

    async fn allocate(&self, tx: &mut MemTxn, trade: TradeId) -> BpResult<()> {
        tx.data.allocated.push(trade);
        Ok(())
    }

    async fn open_ask(&self, tx: &mut MemTxn, bp: BookingPostId) -> BpResult<Option<AskId>> {
        Ok(tx
            .data
            .asks
            .iter()
            .find(|a| a.booking_post_id == Some(bp) && a.state == AskState::Open)
            .map(|a| a.id))
    }

    async fn expire_ask(&self, tx: &mut MemTxn, ask: AskId) -> BpResult<bool> {
        Ok(set_ask(tx, ask, AskState::Expired))
    }

    async fn answer_ask(&self, tx: &mut MemTxn, ask: AskId) -> BpResult<bool> {
        Ok(set_ask(tx, ask, AskState::Answered))
    }

    async fn insert_ask(&self, tx: &mut MemTxn, bp: Option<BookingPostId>) -> BpResult<AskId> {
        let id = AskId::new(tx.data.id());
        tx.data.asks.push(AskRow {
            id,
            booking_post_id: bp,
            state: AskState::Open,
        });
        Ok(id)
    }

    async fn raise_alert(
        &self,
        tx: &mut MemTxn,
        bp: BookingPostId,
        kind: AlertKind,
        at: UtcTime,
    ) -> BpResult<bool> {
        if self.knobs().fail_alerts {
            return Err(BookingPostError::Db(ErrorCode::Busy));
        }
        let alerts = &mut tx.data.alerts;
        if alerts
            .iter()
            .any(|a| a.booking_post_id == bp && a.kind == kind)
        {
            return Ok(false);
        }
        alerts.push(AlertRow {
            booking_post_id: bp,
            kind,
            at,
            retired_at: None,
        });
        Ok(true)
    }

    async fn retire_alerts(&self, tx: &mut MemTxn, bp: BookingPostId, at: UtcTime) -> BpResult<()> {
        for a in tx.data.alerts.iter_mut() {
            if a.booking_post_id == bp && a.retired_at.is_none() {
                a.retired_at = Some(at);
            }
        }
        Ok(())
    }

    async fn insert_note(&self, tx: &mut MemTxn, bp: BookingPostId, text: &str) -> BpResult<()> {
        tx.data.notes.push(NoteRow {
            booking_post_id: bp,
            text: text.to_owned(),
        });
        Ok(())
    }

    async fn allowlist(&self, tx: &mut MemTxn) -> BpResult<(Vec<String>, String)> {
        let jids = tx.data.allowlist.last().cloned().unwrap_or_default();
        Ok((jids, tx.data.bullion_jid.clone()))
    }

    async fn set_allowlist(&self, tx: &mut MemTxn, jids: Vec<String>) -> BpResult<()> {
        let d = &mut tx.data;
        let pinned = jids.contains(&d.bullion_jid);
        if !pinned && d.booking_posts.iter().any(|b| !b.state.is_final()) {
            return Err(BookingPostError::BullionPinned);
        }
        d.allowlist.push(jids);
        Ok(())
    }

    async fn ledger_head(&self, tx: &mut MemTxn) -> BpResult<()> {
        tx.data.ledger_steps += 1;
        Ok(())
    }

    async fn triggers(&self, names: &[&'static str]) -> BpResult<Vec<(String, char)>> {
        Ok(lock(&self.data)
            .triggers
            .iter()
            .filter(|(n, _)| names.contains(&n.as_str()))
            .cloned()
            .collect())
    }
}

fn set_ask(tx: &mut MemTxn, ask: AskId, to: AskState) -> bool {
    match tx.data.asks.iter_mut().find(|a| a.id == ask) {
        Some(a) if a.state == AskState::Open => {
            a.state = to;
            true
        }
        _ => false,
    }
}
