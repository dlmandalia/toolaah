//! U2.64 M38 net settle note: the M38 i128 settle amount, the NET_SHORT and NET_EXTRA net notes,
//! and the settle body behind the U2.63 `NetSettle` seam (04-lld/12-delta-v061-txn2.md §1, §5;
//! 12-delta-v061-api.md §2, §4, §6; FR-159, FR-163).
//!
//! - [`settle_amount`] (api §4): `wr = Σ w_t_e4 × r_t_p`, `N = net_short_e4 × (fix_rate_p × w_e4 −
//!   wr)`, `D = w_e4 × 10^4 × 100`, `|amt| = (|N| + D/2) / D`. i128 only here, one division,
//!   half-up to the rupee, every step checked. CN or DN comes from U2.57 [`note_kind`] with side
//!   sell and the sign of `N`.
//! - [`NetNotes::issue_net_extra`] (txn2 §1 B3-B5): the NET_EXTRA DN of bill path B on an issued
//!   invoice. Always a DN (R-5); the FR-45 rupee of `amount_p` is the amount.
//! - [`NetNotes::settle`] (txn2 §5 steps 2-6): net CAS PD > ST, `p_rem`, member rates and the
//!   amount, the N1 stamp through [`NetSettleStore::stamp_members`], the linked invoice read, and
//!   the NET_SHORT note when the amount is not 0. It returns the K `SHORT_PRICE_DIFF` events. The
//!   U2.63 seam leaves step 7 (ask CAS), claim DONE and the head CTE to the caller (`net_ask`
//!   flow), so this body does not touch `ask`.
//!
//! Both notes reuse U2.26 `series_lock` / `series_advance` / `number_insert`, `seed_next`,
//! `number_format`, `fy_label` and `render`; only the note INSERT is new
//! ([`NetSettleStore::net_note_insert`], which also binds `net_id`, `net_kind` and
//! `linked_inv_no`). Opens, commits and rolls back nothing; an error leaves the caller to ROLLBACK.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]
#![deny(clippy::arithmetic_side_effects)]

use std::borrow::Cow;
use std::future::Future;
use std::sync::Arc;

use toolaah_ports::{
    Clock, Db, Error, ErrorCode, IstDate, NewEvent, NoteDirection, NoteId, NoteKind, NoteStatus,
    Settings, SettlementId, Side, Source, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{IssuerId, Money, PartyId, Qty, TradeId, Version};

use crate::note::{DEFAULT_ISSUER_KEY, NoteStore, Notes, NumberRef, fy_label, render};
use crate::short_settle_note::{ShortSettleSign, direction, note_kind};

/// Step 2: net `$1` PD > ST with `$2` fix_mcx_p, `$3` fix_prem_p, `$4` fix_rate_p. 0 rows is 2030
/// and gates every later statement.
pub const NET_SETTLE_CAS_SQL: &str = "UPDATE delivery_net SET status = 'SETTLED', fix_mcx_p = $2, fix_prem_p = $3, fix_rate_p = $4 WHERE id = $1 AND status = 'PRICE_DIFF_AWAIT_FIX'";

/// Step 2b, under the net CAS: `p_rem = -net_e4 - Σ credit_e4` of net `$1`.
pub const NET_P_REM_SQL: &str = "SELECT (-n.net_e4 - COALESCE((SELECT SUM(credit_e4) FROM delivery_net_credit WHERE net_id = n.id), 0))::bigint FROM delivery_net n WHERE n.id = $1";

/// Steps 5-6, no lock: the current invoice of the chain net `$1` is linked to (D-631 issuer and the
/// `linked_inv_no` copy); no row when the net has no link.
pub const NET_LINKED_INVOICE_SQL: &str = "SELECT i.invoice_no, i.issuer_id FROM delivery_net_invoice dni JOIN invoice i ON i.chain_root_id = dni.invoice_chain_root_id AND i.is_current WHERE dni.net_id = $1";

/// Step 6: the ISSUED net note. Settlement, booking serial, booked MCX and diff/kg are NULL (a net
/// spans several trades); the snapshot is in `reason`. `$13` net_id, `$14` net_kind, `$15`
/// linked_inv_no (NULL when unlinked).
pub const NET_NOTE_INSERT_SQL: &str = "INSERT INTO note (issuer_id, fy, settlement_id, note_date, kind, party_id, booking_serial, reason, qty, booked_mcx_paise, sqoff_mcx_paise, diff_paise_per_kg, amount_rupee, direction, source, note_number, status, net_id, net_kind, linked_inv_no) VALUES ($1, $2, NULL, $3, $4, $5, NULL, $6, $7, NULL, $8, NULL, $9, $10, $11, $12, 'ISSUED', $13, $14, $15) RETURNING id";

/// Unique indexes whose 23505 is a code defect (api §2): 500 + alert.
pub const ALERT_INDEXES: &[&str] = &["ux_note_net_issued", "ux_event_net", "ux_inv_line_net"];
/// P0001 message of the issued-invoice guards (api §2: 2024).
pub const INVOICE_ISSUED_RULE: &str = "toolaah:invoice_issued";
/// FR-162 event action of every net settlement event.
pub const ACTION: &str = "extra_short_settlement";
/// `kind` of the settle events.
pub const SHORT_PRICE_DIFF: &str = "SHORT_PRICE_DIFF";

/// `note.net_kind` (0215, Q-4); `note.kind` stays CN|DN.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NetNoteKind {
    /// `NET_EXTRA`: net extra billed on an issued invoice (always a DN, R-5).
    NetExtra,
    /// `NET_SHORT`: price difference on a settled net short.
    NetShort,
}

impl NetNoteKind {
    /// The column value.
    pub const fn as_str(self) -> &'static str {
        match self {
            NetNoteKind::NetExtra => "NET_EXTRA",
            NetNoteKind::NetShort => "NET_SHORT",
        }
    }
}

/// A fix in integer paise, `rate = mcx + prem` (the U2.63 `Fix`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetFix {
    /// `fix_mcx_p`.
    pub mcx: Money,
    /// `fix_prem_p`.
    pub prem: Money,
    /// `fix_rate_p`.
    pub rate: Money,
}

/// One member's weight and FR-159 own booked rate (step 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemberRate {
    /// The member trade.
    pub trade: TradeId,
    /// `delivery_net_trade.w_e4` (`w_t_e4`).
    pub w_e4: i64,
    /// The integer-paise own booked rate FR-159 uses; `None` when the trade has none (2031).
    pub rate_p: Option<i64>,
}

/// A member trade the caller locked; its version is the event `version`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetMember {
    /// The trade.
    pub trade: TradeId,
    /// `trade.version` under the caller's lock.
    pub version: Version,
}

/// The linked current invoice, read without a lock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedInvoice {
    /// `invoice.invoice_no`, copied into `linked_inv_no` and the events' `inv_no`.
    pub invoice_no: String,
    /// `invoice.issuer_id`, the note series issuer (D-631).
    pub issuer: IssuerId,
}

/// An ISSUED net note row (0200 + 0215 columns).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetNoteRecord {
    /// `id`; 0 until inserted.
    pub id: NoteId,
    /// `issuer_id`.
    pub issuer: IssuerId,
    /// `fy`.
    pub fy: String,
    /// `settlement_id`: always NULL.
    pub settlement_id: Option<SettlementId>,
    /// `note_date`.
    pub note_date: IstDate,
    /// `kind`: CN or DN.
    pub kind: NoteKind,
    /// `party_id`: the net's party.
    pub party: PartyId,
    /// `booking_serial`: always NULL.
    pub booking_serial: Option<i32>,
    /// `reason`: the snapshot.
    pub reason: String,
    /// `qty`: `net_short_e4` (= `p_rem`) or the net extra, 1e-4 kg.
    pub qty: Qty,
    /// `booked_mcx_paise`: always NULL.
    pub booked_mcx: Option<Money>,
    /// `sqoff_mcx_paise`: `fix_rate_p`.
    pub sqoff_mcx: Money,
    /// `diff_paise_per_kg`: always NULL.
    pub diff_per_kg: Option<Money>,
    /// `amount_rupee`: DN positive, CN negative (U2.26).
    pub amount_rupee: i64,
    /// FR-45 round-off of a NET_EXTRA amount in paise (not stored); `None` on NET_SHORT.
    pub round_off: Option<Money>,
    /// `direction`.
    pub direction: NoteDirection,
    /// `source`.
    pub source: Source,
    /// `note_number`.
    pub note_number: String,
    /// `status`: always ISSUED.
    pub status: NoteStatus,
    /// `net_id`.
    pub net_id: i64,
    /// `net_kind`.
    pub net_kind: NetNoteKind,
    /// `linked_inv_no`: a plain copy, only when linked.
    pub linked_inv_no: Option<String>,
}

/// The settle statements this module adds to U2.26's [`NoteStore`], each in the caller's `tx`.
pub trait NetSettleStore: NoteStore {
    /// Step 2: [`NET_SETTLE_CAS_SQL`]; returns the row count.
    fn net_settle_cas(
        &self,
        tx: &mut Box<dyn Tx>,
        net_id: i64,
        fix: NetFix,
    ) -> impl Future<Output = Result<u64, Error>> + Send;
    /// Step 2b: [`NET_P_REM_SQL`]; `None` when the net is missing.
    fn net_p_rem(
        &self,
        tx: &mut Box<dyn Tx>,
        net_id: i64,
    ) -> impl Future<Output = Result<Option<i64>, Error>> + Send;
    /// Step 3: every member's `w_e4` (from `delivery_net_trade`) and own booked rate, by trade id.
    fn member_rates(
        &self,
        tx: &mut Box<dyn Tx>,
        net_id: i64,
    ) -> impl Future<Output = Result<Vec<MemberRate>, Error>> + Send;
    /// Step 4, the N1 stamp seam. Production body:
    /// `toolaah_delivery::extra_short::net_settle_stamp::stamp_net_members_closed_short(tx, net_id)`
    /// (wired in core-bin). Returns the members stamped; 0 is fine.
    fn stamp_members(
        &self,
        tx: &mut Box<dyn Tx>,
        net_id: i64,
    ) -> impl Future<Output = Result<u64, Error>> + Send;
    /// [`NET_LINKED_INVOICE_SQL`]; `None` when the net has no link.
    fn linked_invoice(
        &self,
        tx: &mut Box<dyn Tx>,
        net_id: i64,
    ) -> impl Future<Output = Result<Option<LinkedInvoice>, Error>> + Send;
    /// [`NET_NOTE_INSERT_SQL`]; returns the new note id. `record.id` is ignored.
    fn net_note_insert(
        &self,
        tx: &mut Box<dyn Tx>,
        record: &NetNoteRecord,
    ) -> impl Future<Output = Result<NoteId, Error>> + Send;
}

/// A refused net settle or note, or a port error passed through. Every arm leaves the caller to
/// ROLLBACK.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // `Port` carries `toolaah_ports::Error` by value.
pub enum NetNoteError {
    /// 2030 `SHORT_PICK_REFUSED` (409): the PD > ST net CAS hit 0 rows.
    Refused,
    /// 2031 `NET_BOOKED_RATE_INCOMPLETE` (409): a member has no integer-paise own booked rate.
    RateIncomplete,
    /// 2024 `INVOICE_QUERY_GUARD_TRIPPED` (409): `toolaah:invoice_issued`.
    InvoiceIssued,
    /// 500 + alert (9001): a code defect (23505 on a net unique index, overflow, `p_rem <= 0`, a
    /// NET_EXTRA that rounds to Rs 0).
    Alert(Cow<'static, str>),
    /// Any other error, unchanged.
    Port(Error),
}

impl NetNoteError {
    /// The code number.
    pub fn code(&self) -> u16 {
        match self {
            NetNoteError::Refused => 2030,
            NetNoteError::RateIncomplete => 2031,
            NetNoteError::InvoiceIssued => 2024,
            NetNoteError::Alert(_) => ErrorCode::Internal.num(),
            NetNoteError::Port(e) => e.code.num(),
        }
    }

    /// The code name.
    pub fn name(&self) -> &'static str {
        match self {
            NetNoteError::Refused => "SHORT_PICK_REFUSED",
            NetNoteError::RateIncomplete => "NET_BOOKED_RATE_INCOMPLETE",
            NetNoteError::InvoiceIssued => "INVOICE_QUERY_GUARD_TRIPPED",
            NetNoteError::Alert(_) => ErrorCode::Internal.as_str(),
            NetNoteError::Port(e) => e.code.as_str(),
        }
    }

    /// HTTP status; `None` for `Port` (the wrapped code's status applies).
    pub fn http(&self) -> Option<u16> {
        match self {
            NetNoteError::Refused | NetNoteError::RateIncomplete | NetNoteError::InvoiceIssued => {
                Some(409)
            }
            NetNoteError::Alert(_) => Some(500),
            NetNoteError::Port(_) => None,
        }
    }

    /// `true` when wiring must raise an alert.
    pub fn alert(&self) -> bool {
        matches!(self, NetNoteError::Alert(_))
    }
}

/// The api §2 map, the one place a database error of this module becomes a refusal. The `Tx` port
/// carries no SQLSTATE: the adapter keeps the server message in `detail`, so the index or rule name
/// decides.
/// - a name in [`ALERT_INDEXES`] (23505 on `ux_note_net_issued`, `ux_event_net`,
///   `ux_inv_line_net`) is [`NetNoteError::Alert`];
/// - [`INVOICE_ISSUED_RULE`] is [`NetNoteError::InvoiceIssued`] (2024);
/// - anything else is unchanged.
pub fn map_error(e: Error) -> NetNoteError {
    let detail = e.detail.as_ref();
    if let Some(index) = ALERT_INDEXES.iter().find(|i| detail.contains(**i)) {
        NetNoteError::Alert(format!("23505 on {index}: {detail}").into())
    } else if detail.contains(INVOICE_ISSUED_RULE) {
        NetNoteError::InvoiceIssued
    } else {
        NetNoteError::Port(e)
    }
}

fn overflow(what: &'static str) -> NetNoteError {
    NetNoteError::Alert(format!("net settle amount overflow: {what}").into())
}

/// The M38 amount of one settle and its snapshot values (api §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettleAmount {
    /// `Σ w_t_e4 × r_t_p`.
    pub wr: i128,
    /// `Σ w_t_e4`.
    pub w_e4: i64,
    /// `N`; its sign picks CN or DN.
    pub n: i128,
    /// `|amt|` in whole rupees; 0 means no note.
    pub rupees: i64,
}

/// api §4: `N = net_short_e4 × (fix_rate_p × w_e4 − wr)`, `D = w_e4 × 10^4 × 100`, `|amt| = (|N| +
/// D/2) / D`, one division. `members` are `(w_t_e4, r_t_p)`. No members, a weight <= 0 or any
/// overflow is [`NetNoteError::Alert`], never a wrap.
pub fn settle_amount(
    members: &[(i64, i64)],
    fix_rate_p: i64,
    net_short_e4: i64,
) -> Result<SettleAmount, NetNoteError> {
    let mut wr: i128 = 0;
    let mut w: i64 = 0;
    for &(w_t, r_t) in members {
        if w_t <= 0 {
            return Err(NetNoteError::Alert("net member weight <= 0".into()));
        }
        wr = i128::from(w_t)
            .checked_mul(i128::from(r_t))
            .and_then(|p| wr.checked_add(p))
            .ok_or_else(|| overflow("wr"))?;
        w = w.checked_add(w_t).ok_or_else(|| overflow("w_e4"))?;
    }
    if w == 0 {
        return Err(NetNoteError::Alert("net has no members".into()));
    }
    let n = i128::from(fix_rate_p)
        .checked_mul(i128::from(w))
        .and_then(|fw| fw.checked_sub(wr))
        .and_then(|diff| diff.checked_mul(i128::from(net_short_e4)))
        .ok_or_else(|| overflow("N"))?;
    let d = i128::from(w)
        .checked_mul(1_000_000)
        .ok_or_else(|| overflow("D"))?;
    let rupees = n
        .checked_abs()
        .and_then(|a| a.checked_add(d / 2))
        .and_then(|a| a.checked_div(d))
        .and_then(|r| i64::try_from(r).ok())
        .ok_or_else(|| overflow("amount"))?;
    Ok(SettleAmount {
        wr,
        w_e4: w,
        n,
        rupees,
    })
}

/// The NET_EXTRA DN of bill path B on an issued invoice (txn2 §1 B3-B5). The docs bill path calls
/// it through its note seam; core-bin wires the two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetExtraNote {
    /// `net_id`.
    pub net_id: i64,
    /// The net's party.
    pub party: PartyId,
    /// B2 `issuer_id`: the series issuer.
    pub issuer: IssuerId,
    /// B2 `invoice_no`, copied into `linked_inv_no`.
    pub linked_inv_no: String,
    /// The net extra, 1e-4 kg (`net_e4` > 0); the note `qty`.
    pub net_extra_e4: i64,
    /// `fix_rate_p`; the note `sqoff_mcx_paise`.
    pub fix_rate_p: i64,
    /// N2 `amount_p` from the bill path, exact paise.
    pub amount_p: i64,
    /// `wa|ui`.
    pub source: Source,
}

/// A settle on a PRICE_DIFF_AWAIT_FIX net (txn2 §5), after the caller's fence (0) and members
/// lock (1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetSettle {
    /// `delivery_net.id`.
    pub net_id: i64,
    /// The net's party.
    pub party: PartyId,
    /// The net's original `net_e4` (< 0).
    pub net_e4: i64,
    /// The net's `petis` (`petis_combined`).
    pub petis: i64,
    /// The members the caller locked, by trade id.
    pub members: Vec<NetMember>,
    /// The parsed fix.
    pub fix: NetFix,
    /// The `short_settle_sign` in force.
    pub sign_rule: ShortSettleSign,
    /// Event time.
    pub at: UtcTime,
}

/// What [`NetNotes::settle`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetSettled {
    /// `p_rem`, the `net_short_e4` everywhere after step 2b.
    pub p_rem: i64,
    /// The amount and its snapshot.
    pub amount: SettleAmount,
    /// The NET_SHORT note; `None` when the amount is 0.
    pub note: Option<Box<NetNoteRecord>>,
    /// The K `SHORT_PRICE_DIFF` events, one per member, for the caller's head CTE.
    pub events: Vec<NewEvent>,
}

/// The fields of one net note before series, number and insert.
struct Draft {
    net_id: i64,
    net_kind: NetNoteKind,
    kind: NoteKind,
    issuer: IssuerId,
    party: PartyId,
    reason: String,
    qty: Qty,
    fix_rate: Money,
    amount_rupee: i64,
    round_off: Option<Money>,
    linked_inv_no: Option<String>,
    source: Source,
}

/// Net notes and the net settle body over a [`NetSettleStore`].
pub struct NetNotes<S: NetSettleStore> {
    notes: Notes<S>,
    store: S,
    settings: Arc<dyn Settings>,
    clock: Arc<dyn Clock>,
}

impl<S: NetSettleStore + Clone> NetNotes<S> {
    /// Builds the service; `db` is only for U2.26 [`Notes`].
    pub fn new(
        db: Arc<dyn Db>,
        settings: Arc<dyn Settings>,
        clock: Arc<dyn Clock>,
        store: S,
    ) -> NetNotes<S> {
        NetNotes {
            notes: Notes::new(db, settings.clone(), clock.clone(), store.clone()),
            store,
            settings,
            clock,
        }
    }
}

impl<S: NetSettleStore> NetNotes<S> {
    /// txn2 §1 B3-B5: `series` (DN, B2 issuer) FOR UPDATE, the ISSUED NET_EXTRA DN, `note_number`.
    /// The amount is the FR-45 half-up rupee of `amount_p`; Rs 0 or `amount_p <= 0` is
    /// [`NetNoteError::Alert`] with no statement run.
    pub async fn issue_net_extra(
        &self,
        tx: &mut Box<dyn Tx>,
        req: &NetExtraNote,
    ) -> Result<NetNoteRecord, NetNoteError> {
        if req.amount_p <= 0 {
            return Err(NetNoteError::Alert("NET_EXTRA amount_p <= 0".into()));
        }
        let rounded = Money::from_paise(req.amount_p)
            .round_rupee()
            .map_err(|_| overflow("NET_EXTRA amount"))?;
        let amount_rupee = rounded.rounded.paise() / 100;
        if amount_rupee == 0 {
            return Err(NetNoteError::Alert(
                "NET_EXTRA amount rounds to Rs 0".into(),
            ));
        }
        let draft = Draft {
            net_id: req.net_id,
            net_kind: NetNoteKind::NetExtra,
            kind: NoteKind::Dn,
            issuer: req.issuer,
            party: req.party,
            reason: format!(
                "FR-163 net extra; net_id={}; net_e4={}; fix_p={}; amount_p={}",
                req.net_id, req.net_extra_e4, req.fix_rate_p, req.amount_p
            ),
            qty: Qty::from_e4(req.net_extra_e4),
            fix_rate: Money::from_paise(req.fix_rate_p),
            amount_rupee,
            round_off: Some(rounded.round_off),
            linked_inv_no: Some(req.linked_inv_no.clone()),
            source: req.source,
        };
        self.issue(tx, draft).await
    }

    /// txn2 §5 steps 2-6 in the caller's `tx`; see the module docs. Net CAS 0 rows is
    /// [`NetNoteError::Refused`] with no later statement, `p_rem <= 0` is
    /// [`NetNoteError::Alert`], a member with no rate is [`NetNoteError::RateIncomplete`]; all
    /// three run no stamp and issue no note. Amount 0 takes no series lock and issues no note,
    /// and still returns the events.
    pub async fn settle(
        &self,
        tx: &mut Box<dyn Tx>,
        ctx: &WriteCtx,
        req: &NetSettle,
    ) -> Result<NetSettled, NetNoteError> {
        let rows = self
            .store
            .net_settle_cas(tx, req.net_id, req.fix)
            .await
            .map_err(map_error)?;
        if rows != 1 {
            return Err(NetNoteError::Refused);
        }
        let p_rem = self
            .store
            .net_p_rem(tx, req.net_id)
            .await
            .map_err(map_error)?
            .ok_or(NetNoteError::Alert("settled net is missing".into()))?;
        if p_rem <= 0 {
            return Err(NetNoteError::Alert(
                format!("net {} p_rem {p_rem} <= 0 at settle", req.net_id).into(),
            ));
        }
        let rates = self
            .store
            .member_rates(tx, req.net_id)
            .await
            .map_err(map_error)?;
        let mut pairs = Vec::with_capacity(rates.len());
        for m in &rates {
            let Some(r) = m.rate_p else {
                return Err(NetNoteError::RateIncomplete);
            };
            pairs.push((m.w_e4, r));
        }
        let fix_p = req.fix.rate.paise();
        let amount = settle_amount(&pairs, fix_p, p_rem)?;
        self.store
            .stamp_members(tx, req.net_id)
            .await
            .map_err(map_error)?;
        let linked = self
            .store
            .linked_invoice(tx, req.net_id)
            .await
            .map_err(map_error)?;
        let snapshot = format!(
            "wr={}; w_e4={}; fix_p={fix_p}; net_short_e4={p_rem}; net_e4={}; sign_rule={}",
            amount.wr,
            amount.w_e4,
            req.net_e4,
            req.sign_rule.as_str()
        );
        let kind = note_kind(req.sign_rule, Side::Sell, amount.n.cmp(&0)).map_err(map_error)?;
        let note = match kind {
            Some(kind) if amount.rupees != 0 => {
                let issuer = match &linked {
                    Some(l) => l.issuer,
                    None => default_issuer(self.settings.as_ref()).map_err(map_error)?,
                };
                let amount_rupee = match kind {
                    NoteKind::Dn => amount.rupees,
                    NoteKind::Cn => amount
                        .rupees
                        .checked_neg()
                        .ok_or_else(|| overflow("amount sign"))?,
                };
                let draft = Draft {
                    net_id: req.net_id,
                    net_kind: NetNoteKind::NetShort,
                    kind,
                    issuer,
                    party: req.party,
                    reason: format!("FR-159 net short settle; {snapshot}"),
                    qty: Qty::from_e4(p_rem),
                    fix_rate: req.fix.rate,
                    amount_rupee,
                    round_off: None,
                    linked_inv_no: linked.as_ref().map(|l| l.invoice_no.clone()),
                    source: ctx.source,
                };
                Some(Box::new(self.issue(tx, draft).await?))
            }
            _ => None,
        };
        let inv_no = linked.as_ref().map(|l| l.invoice_no.as_str());
        let events = req
            .members
            .iter()
            .map(|m| {
                let mut event = NewEvent::new(
                    req.at,
                    ctx.actor.clone(),
                    ctx.source,
                    ACTION,
                    "trade",
                    m.trade.get().to_string(),
                    m.version,
                );
                event.msg_id = ctx.msg_id.clone();
                event.after = Some(format!(
                    "{{\"kind\":\"{SHORT_PRICE_DIFF}\",\"net_id\":{},\"inv_no\":{},\"petis_combined\":{},\"net_e4\":{},\"net_short_e4\":{p_rem},\"rate_paise\":{fix_p},\"sign_rule\":\"{}\",\"wr\":{},\"w_e4\":{},\"fix_p\":{fix_p}}}",
                    req.net_id,
                    inv_no.map_or_else(|| "null".to_owned(), json_str),
                    req.petis,
                    req.net_e4,
                    req.sign_rule.as_str(),
                    amount.wr,
                    amount.w_e4,
                ));
                event
            })
            .collect();
        Ok(NetSettled {
            p_rem,
            amount,
            note,
            events,
        })
    }

    /// U2.26 issue steps with the net INSERT: `series` FOR UPDATE + advance, the note, then
    /// `note_number` (rev 0).
    async fn issue(&self, tx: &mut Box<dyn Tx>, d: Draft) -> Result<NetNoteRecord, NetNoteError> {
        let today = self.clock.today_ist();
        let fy = fy_label(today);
        let seed_next = self
            .notes
            .seed_next(d.issuer, &fy, d.kind)
            .map_err(map_error)?;
        let format = self.notes.number_format().map_err(map_error)?;
        let series = self
            .store
            .series_lock(tx, d.issuer, d.kind, &fy, seed_next)
            .await
            .map_err(map_error)?;
        let n = series.next_no;
        self.store
            .series_advance(tx, series.id, n)
            .await
            .map_err(map_error)?;
        let mut record = NetNoteRecord {
            id: NoteId::new(0),
            issuer: d.issuer,
            fy: fy.clone(),
            settlement_id: None,
            note_date: today,
            kind: d.kind,
            party: d.party,
            booking_serial: None,
            reason: d.reason,
            qty: d.qty,
            booked_mcx: None,
            sqoff_mcx: d.fix_rate,
            diff_per_kg: None,
            amount_rupee: d.amount_rupee,
            round_off: d.round_off,
            direction: direction(d.kind),
            source: d.source,
            note_number: render(&format, d.kind, &fy, n),
            status: NoteStatus::Issued,
            net_id: d.net_id,
            net_kind: d.net_kind,
            linked_inv_no: d.linked_inv_no,
        };
        record.id = self
            .store
            .net_note_insert(tx, &record)
            .await
            .map_err(map_error)?;
        let number = NumberRef {
            series_id: series.id,
            n,
            rev: 0,
        };
        self.store
            .number_insert(tx, number, record.id)
            .await
            .map_err(map_error)?;
        Ok(record)
    }
}

/// Settings `default_issuer` (D-631, as in `resolve_issuer`): a JSON integer or a string of
/// digits, > 0. Absent or unparsable is 1001 `VALIDATION`.
fn default_issuer(settings: &dyn Settings) -> Result<IssuerId, Error> {
    let bad = |rule: &'static str| {
        let mut e = Error::new(ErrorCode::Validation, rule);
        e.fields
            .push(toolaah_ports::FieldErr::new(DEFAULT_ISSUER_KEY, rule));
        e
    };
    let value = match settings.get(DEFAULT_ISSUER_KEY) {
        Ok(s) => s.value,
        Err(e) if e.code == ErrorCode::NotFound => {
            return Err(bad("net has no invoice link and default_issuer is not set"));
        }
        Err(e) => return Err(e),
    };
    let text = value.trim();
    let digits = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(text);
    digits
        .parse::<i64>()
        .ok()
        .filter(|i| *i > 0)
        .map(IssuerId::new)
        .ok_or_else(|| bad("default_issuer is not an issuer id"))
}

/// `s` as a JSON string literal: `"` and `\` escaped, control characters as `\u00XX`.
fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len().saturating_add(2));
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
