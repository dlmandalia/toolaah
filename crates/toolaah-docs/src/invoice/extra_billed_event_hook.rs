#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::arithmetic_side_effects
)]
// `ExtraBilledError::Store` carries `toolaah_ports::Error`, which is >= 256 bytes by contract
// (04-lld/00-error-codes §1), so result_large_err is allowed here.
#![allow(clippy::result_large_err)]
//! CR-037 FR-162 `EXTRA_BILLED` event hook on the FR-55 extra invoice line (U2.52, M14+M38).
//!
//! Inside the caller's open FR-55 txn, [`append_extra_billed`] appends exactly one event with
//! `action='extra_short_settlement'` whose rate and invoice ids are copied from the invoice line
//! written in the same txn (04-lld/10-delta-v053-txn.md §4 M3 step 5, §6 r2):
//! - The caller holds `trade FOR UPDATE` as the first and only trade lock. If it holds
//!   `FOR SHARE`, the hook refuses with [`ExtraBilledError::NeedsExclusiveTradeLock`] and writes
//!   nothing; the caller must ROLLBACK and retry once in X. The hook never locks, reads or
//!   upgrades `trade` itself.
//! - The event's `after` is `{kind, rate_paise, invoice_id, invoice_line_id}` (q2). The 0212
//!   trigger (U2.56) re-checks it against the invoice line at INSERT.
//! - It never commits, opens a txn or retries.
//!
//! CR-064 (v061 M3): [`append_extra_billed_unless_new_member`] skips the event for a trade that
//! became a net member in this handover txn (the net bills that kg); members of older nets and
//! non-members run CR-037 unchanged. [`fr55_extra_qty_e4`] is the FR-55 later-delivery quantity,
//! and [`M3_MEMBER_WA_PATH`] / [`M3_MEMBER_UI_PATH`] take `delivery_net` before `excess_entry`
//! (F8, CR-061).
//!
//! [`render_latest_extra_billed`] renders `Extra billed @{rate} inv {N}` from the max-`seq`
//! settlement event (04-lld/11-delta-v057-data.md §3, §4; 11-delta-v057-api.md §2), using
//! integers only.

use std::fmt::Write as _;
use std::future::Future;

use toolaah_ports::{Error, NewEvent, Source, Tx, UtcTime};
use toolaah_types::{EventSeq, Version};

/// `event.action` for every FR-162 settlement event (txn.md §6).
pub const EXTRA_BILLED_ACTION: &str = "extra_short_settlement";

/// `after.kind` of the FR-55 extra-billing event (data.md §4).
pub const EXTRA_BILLED_KIND: &str = "EXTRA_BILLED";

/// Hook and renderer errors. None of them maps to a new error code.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // `Store` carries `toolaah_ports::Error` by value.
pub enum ExtraBilledError {
    /// The caller holds `trade FOR SHARE`: ROLLBACK and retry once in X (never upgrade).
    NeedsExclusiveTradeLock,
    /// The invoice line belongs to another trade than the one the caller locked.
    TradeMismatch {
        locked_trade_id: i64,
        line_trade_id: i64,
    },
    /// The store's append failed; returned unchanged with no retry.
    Store(Error),
    /// A rate below zero cannot be rendered.
    NegativeRate { rate_paise: i64 },
    /// The latest `EXTRA_BILLED` event has no rate.
    MissingRate { seq: i64 },
    /// The latest `EXTRA_BILLED` event has no invoice number.
    MissingInvoiceNo { seq: i64 },
    /// CR-064: the FR-55 extra quantity overflowed i64.
    QtyOverflow,
}

/// The trade's net membership as the caller's txn sees it (CR-064, v061 M3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetMembership {
    /// Not in any net.
    NotMember,
    /// Member of a net created before this txn.
    OlderNet,
    /// Became a member of a net created in this handover txn.
    NewInThisTxn,
}

/// The `trade` lock the caller holds in this txn (M3 step 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TradeLock {
    ForUpdate,
    ForShare,
}

/// The invoice line row the caller wrote at M3 step 3 in this txn. It is the only source of the
/// event's rate and invoice ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvoiceLineWritten {
    pub trade_id: i64,
    pub invoice_id: i64,
    pub invoice_line_id: i64,
    pub rate_paise: i64,
}

/// Event fields the caller supplies (schemas/event.schema.json).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtraBilledCtx {
    pub at: UtcTime,
    pub actor: String,
    pub source: Source,
    pub version: Version,
    pub msg_id: Option<String>,
}

/// Event store used inside the caller's txn. No method locks, reads or writes `trade`.
pub trait ExtraBilledStore: Sync {
    /// Appends one event in the caller's head step (M3 step 5). The real impl delegates to the
    /// ledger head CTE (`toolaah_ports::Ledger::append`); the 0212 trigger (U2.56) re-checks q2
    /// at INSERT.
    fn append_event(
        &self,
        tx: &mut Box<dyn Tx>,
        event: NewEvent,
    ) -> impl Future<Output = Result<EventSeq, Error>> + Send;
}

/// Mode of one step on the M3 path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepMode {
    ForUpdate,
    ForShare,
    Insert,
    Update,
    /// The ledger head CTE that appends the event.
    Append,
}

/// M3 WA arm in `contracts/sql/lock_order.txt` slot names (txn.md §4; do not re-sequence).
/// Step 0 is the `msg_claim` fence; there is exactly one `trade` step, ForUpdate. The invoice
/// line is written at the `invoice` slot (F8 doc→invoice). The last step is the EXTRA_BILLED
/// event in the ledger head CTE.
pub const M3_WA_PATH: &[(&str, StepMode)] = &[
    ("msg_claim", StepMode::ForUpdate),
    ("trade", StepMode::ForUpdate),
    ("receipt", StepMode::Insert),
    ("bar", StepMode::Update),
    ("allocation", StepMode::Insert),
    ("doc", StepMode::Insert),
    ("doc_version", StepMode::Insert),
    ("invoice", StepMode::Insert),
    ("ask", StepMode::Insert),
    ("outbox", StepMode::Insert),
    ("ledger_head", StepMode::Append),
];

/// M3 UI arm: [`M3_WA_PATH`] without the step 0 `msg_claim` fence (txn.md §4; do not
/// re-sequence). Exactly one `trade` step; the invoice line is at the `invoice` slot.
pub const M3_UI_PATH: &[(&str, StepMode)] = &[
    ("trade", StepMode::ForUpdate),
    ("receipt", StepMode::Insert),
    ("bar", StepMode::Update),
    ("allocation", StepMode::Insert),
    ("doc", StepMode::Insert),
    ("doc_version", StepMode::Insert),
    ("invoice", StepMode::Insert),
    ("ask", StepMode::Insert),
    ("outbox", StepMode::Insert),
    ("ledger_head", StepMode::Append),
];

/// M3 WA arm for a net member (CR-064, F8 CR-061): [`M3_WA_PATH`] with `delivery_net` FOR UPDATE
/// and then `excess_entry` INSERT right after `allocation`.
pub const M3_MEMBER_WA_PATH: &[(&str, StepMode)] = &[
    ("msg_claim", StepMode::ForUpdate),
    ("trade", StepMode::ForUpdate),
    ("receipt", StepMode::Insert),
    ("bar", StepMode::Update),
    ("allocation", StepMode::Insert),
    ("delivery_net", StepMode::ForUpdate),
    ("excess_entry", StepMode::Insert),
    ("doc", StepMode::Insert),
    ("doc_version", StepMode::Insert),
    ("invoice", StepMode::Insert),
    ("ask", StepMode::Insert),
    ("outbox", StepMode::Insert),
    ("ledger_head", StepMode::Append),
];

/// M3 UI arm for a net member: [`M3_MEMBER_WA_PATH`] without the step 0 `msg_claim` fence.
pub const M3_MEMBER_UI_PATH: &[(&str, StepMode)] = &[
    ("trade", StepMode::ForUpdate),
    ("receipt", StepMode::Insert),
    ("bar", StepMode::Update),
    ("allocation", StepMode::Insert),
    ("delivery_net", StepMode::ForUpdate),
    ("excess_entry", StepMode::Insert),
    ("doc", StepMode::Insert),
    ("doc_version", StepMode::Insert),
    ("invoice", StepMode::Insert),
    ("ask", StepMode::Insert),
    ("outbox", StepMode::Insert),
    ("ledger_head", StepMode::Append),
];

/// M3 step 5: appends the `EXTRA_BILLED` event for `line` in the caller's txn.
///
/// Refuses `ForShare` and then a line of another trade, both with zero store calls. Otherwise
/// makes exactly one [`ExtraBilledStore::append_event`] call; a store error comes back as
/// [`ExtraBilledError::Store`]. Never commits, opens a txn or retries.
pub async fn append_extra_billed<S: ExtraBilledStore>(
    store: &S,
    tx: &mut Box<dyn Tx>,
    lock: TradeLock,
    locked_trade_id: i64,
    line: &InvoiceLineWritten,
    ctx: ExtraBilledCtx,
) -> Result<EventSeq, ExtraBilledError> {
    if lock == TradeLock::ForShare {
        return Err(ExtraBilledError::NeedsExclusiveTradeLock);
    }
    if line.trade_id != locked_trade_id {
        return Err(ExtraBilledError::TradeMismatch {
            locked_trade_id,
            line_trade_id: line.trade_id,
        });
    }
    let mut event = NewEvent::new(
        ctx.at,
        ctx.actor,
        ctx.source,
        EXTRA_BILLED_ACTION,
        "trade",
        line.trade_id.to_string(),
        ctx.version,
    );
    event.msg_id = ctx.msg_id;
    event.after = Some(format!(
        "{{\"kind\":\"{EXTRA_BILLED_KIND}\",\"rate_paise\":{},\"invoice_id\":{},\"invoice_line_id\":{}}}",
        line.rate_paise, line.invoice_id, line.invoice_line_id
    ));
    store
        .append_event(tx, event)
        .await
        .map_err(ExtraBilledError::Store)
}

/// CR-064 net-member gate around [`append_extra_billed`].
///
/// [`NetMembership::NewInThisTxn`] returns `Ok(None)` before any other check, with zero store
/// calls: the net created in this handover txn bills that kg. Any other membership delegates to
/// [`append_extra_billed`] unchanged and wraps its result in `Some`.
pub async fn append_extra_billed_unless_new_member<S: ExtraBilledStore>(
    store: &S,
    tx: &mut Box<dyn Tx>,
    lock: TradeLock,
    locked_trade_id: i64,
    membership: NetMembership,
    line: &InvoiceLineWritten,
    ctx: ExtraBilledCtx,
) -> Result<Option<EventSeq>, ExtraBilledError> {
    if membership == NetMembership::NewInThisTxn {
        return Ok(None);
    }
    append_extra_billed(store, tx, lock, locked_trade_id, line, ctx)
        .await
        .map(Some)
}

/// FR-55 later-delivery extra quantity in kg × 10^4 (v061 M3):
/// `GREATEST(added - GREATEST(qty - delivered_before, 0), 0)`, checked. 0 for a trade that became
/// a net member in this txn. Overflow is [`ExtraBilledError::QtyOverflow`].
pub fn fr55_extra_qty_e4(
    membership: NetMembership,
    added_e4: i64,
    qty_e4: i64,
    delivered_before_e4: i64,
) -> Result<i64, ExtraBilledError> {
    if membership == NetMembership::NewInThisTxn {
        return Ok(0);
    }
    let open = qty_e4
        .checked_sub(delivered_before_e4)
        .ok_or(ExtraBilledError::QtyOverflow)?
        .max(0);
    Ok(added_e4
        .checked_sub(open)
        .ok_or(ExtraBilledError::QtyOverflow)?
        .max(0))
}

/// Rupees with Indian grouping (last 3 digits, then groups of 2), e.g. `15_200_000` →
/// `1,52,000`. Whole rupees have no decimals; other paise render as `.` and 2 digits, unrounded.
pub fn format_rate_inr(rate_paise: i64) -> Result<String, ExtraBilledError> {
    let paise =
        u64::try_from(rate_paise).map_err(|_| ExtraBilledError::NegativeRate { rate_paise })?;
    let rupees = paise / 100;
    let frac = paise % 100;
    let tail = rupees % 1000;
    let mut rest = rupees / 1000;
    let mut groups = Vec::new();
    while rest > 0 {
        groups.push(rest % 100);
        rest /= 100;
    }
    let mut out = String::new();
    match groups.pop() {
        None => {
            let _ = write!(out, "{tail}");
        }
        Some(first) => {
            let _ = write!(out, "{first}");
            while let Some(g) = groups.pop() {
                let _ = write!(out, ",{g:02}");
            }
            let _ = write!(out, ",{tail:03}");
        }
    }
    if frac != 0 {
        let _ = write!(out, ".{frac:02}");
    }
    Ok(out)
}

/// Kind of a FR-162 settlement event (data.md §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettlementKind {
    ExtraBilled,
    ShortCarryFwd,
    ShortPriceDiff,
}

/// One settlement event as the reader adapter decodes it from `after`, with `invoice_id`
/// resolved to the invoice number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettlementEventView {
    pub seq: i64,
    pub kind: SettlementKind,
    pub rate_paise: Option<i64>,
    pub invoice_no: Option<String>,
}

/// `Extra billed @{rate} inv {N}` from the max-`seq` event, in any slice order. `Ok(None)` when
/// the slice is empty or the latest event is another kind (U2.56/U2.60 own those templates).
pub fn render_latest_extra_billed(
    events: &[SettlementEventView],
) -> Result<Option<String>, ExtraBilledError> {
    let Some(latest) = events.iter().max_by_key(|e| e.seq) else {
        return Ok(None);
    };
    if latest.kind != SettlementKind::ExtraBilled {
        return Ok(None);
    }
    let rate = latest
        .rate_paise
        .ok_or(ExtraBilledError::MissingRate { seq: latest.seq })?;
    let invoice_no = latest
        .invoice_no
        .as_deref()
        .ok_or(ExtraBilledError::MissingInvoiceNo { seq: latest.seq })?;
    Ok(Some(format!(
        "Extra billed @{} inv {invoice_no}",
        format_rate_inr(rate)?
    )))
}
