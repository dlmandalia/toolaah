#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::float_arithmetic,
    clippy::arithmetic_side_effects
)]
// `NetLinkError::Invoice` carries `InvoiceError`, which carries `toolaah_ports::Error` (>= 256 bytes
// by contract, 04-lld/00-error-codes §1), so result_large_err is allowed here.
#![allow(clippy::result_large_err)]
//! U2.64 M14 net invoice link: bill path B and the link (wake) txn (04-lld/12-delta-v061-txn2.md
//! §1, §3; 12-delta-v061-api.md §2, §4, §6; FR-163).
//!
//! - [`bill_path`] (txn2 §1), called only after the caller's net CAS `AWAIT_FIX → EXTRA_BILLED` hit
//!   1 row in the same txn: B1 `doc` FOR UPDATE → `doc_version` read → B2 the chain's current
//!   `invoice` FOR UPDATE (R-3: 0 rows runs B2 once more; 0 again is 3004 after 0 writes). Then,
//!   decided only by `issued_at` under the B2 lock, exactly one of: the CR-064 net line
//!   ([`write_invoice_line`], amount [`net_extra_amount_paise`]) on an unissued invoice, or the
//!   NET_EXTRA DN through [`NetExtraNoteSeam`] on an issued one (0 writes to `invoice` /
//!   `invoice_line`). The fix-reply seam (U2.63 `NetBill`) and [`link`] both use it.
//! - [`link`] (txn2 §3): members `FOR UPDATE` in one statement → `delivery_net` FOR UPDATE → the
//!   link INSERT `ON CONFLICT (net_id) DO NOTHING` (0 rows: same root is idempotent, another root
//!   is 500 + alert) → only on `AWAIT_FIX` with an answered OPEN `net_fix` ask: net CAS (0 rows
//!   keeps the link and stops) → bill path B → ask CAS ANSWERED (0 rows is 2030) → the K
//!   `EXTRA_BILLED` events in one head call.
//!
//! Every statement is a constant here or in [`crate::invoice::sql`], run through
//! [`NetLinkStore`] in the caller's txn. Nothing here opens, commits or rolls back a txn; an error
//! leaves the caller to ROLLBACK. [`map_error`] is the one error map (api §2).

use std::borrow::Cow;
use std::future::Future;

use toolaah_ports::{Error, ErrorCode, NewEvent, Source, Tx, UtcTime, WriteCtx};
use toolaah_types::{TradeId, Version};

use crate::invoice::{
    EXTRA_BILLED_ACTION, EXTRA_BILLED_KIND, InvoiceError, InvoiceLineStore, LineAmount,
    NewInvoiceLine, net_extra_amount_paise, write_invoice_line,
};

/// Link step 1: the ONE member lock statement, `$1` = the member trade ids.
pub const MEMBERS_LOCK_SQL: &str =
    "SELECT id, version FROM trade WHERE id = ANY($1) ORDER BY id FOR UPDATE";

/// Link step 2: net `$1` FOR UPDATE with the columns the link and bill path need.
pub const NET_LOCK_SQL: &str =
    "SELECT status, party_id, do_id, net_e4, petis FROM delivery_net WHERE id = $1 FOR UPDATE";

/// Link step 3 (M7): the link, with a named conflict target. 0 rows reads the stored root.
pub const LINK_INSERT_SQL: &str = "INSERT INTO delivery_net_invoice (net_id, invoice_chain_root_id) VALUES ($1, $2) ON CONFLICT (net_id) DO NOTHING";

/// Link step 3, after a 0-row insert: the root net `$1` is already linked to.
pub const LINK_ROOT_SQL: &str =
    "SELECT invoice_chain_root_id FROM delivery_net_invoice WHERE net_id = $1";

/// Link step 4 guard, plain read: the OPEN `net_fix` ask of net `$1` (text) and its stored answer
/// (the U2.63 `fix_answer_json` keys), NULL when not answered.
pub const FIX_ASK_READ_SQL: &str = "SELECT id, (answer->>'fix_mcx_p')::bigint, (answer->>'fix_prem_p')::bigint, (answer->>'fix_rate_p')::bigint FROM ask WHERE kind = 'net_fix' AND payload->>'net_id' = $1 AND state = 'OPEN'";

/// Link step 4: net `$1` EF > EB with `$2` fix_mcx_p, `$3` fix_prem_p, `$4` fix_rate_p (same text
/// as the U2.63 fix reply CAS).
pub const NET_EXTRA_BILLED_CAS_SQL: &str = "UPDATE delivery_net SET status = 'EXTRA_BILLED', fix_mcx_p = $2, fix_prem_p = $3, fix_rate_p = $4 WHERE id = $1 AND status = 'AWAIT_FIX'";

/// Link step 6: ask `$1` of net `$2` (text) ANSWERED. 0 rows is 2030.
pub const FIX_ASK_ANSWER_CAS_SQL: &str = "UPDATE ask SET state = 'ANSWERED', version = version + 1, updated_at = now() WHERE id = $1 AND kind = 'net_fix' AND payload->>'net_id' = $2 AND state = 'OPEN'";

/// B1: the DO doc `$1` FOR UPDATE and its current version number.
pub const DOC_LOCK_SQL: &str = "SELECT current_ver FROM doc WHERE id = $1 FOR UPDATE";

/// B1: the current `doc_version` of doc `$1` at ver `$2` (read, no lock).
pub const DOC_VERSION_READ_SQL: &str = "SELECT id FROM doc_version WHERE doc_id = $1 AND ver = $2";

/// B2 is [`crate::invoice::sql::INVOICE_LOCK_CURRENT_BY_ROOT`] (CR-064).
pub const INVOICE_LOCK_SQL: &str = crate::invoice::sql::INVOICE_LOCK_CURRENT_BY_ROOT;

/// Unique indexes whose 23505 is a code defect (api §2): 500 + alert.
pub const ALERT_INDEXES: &[&str] = &["ux_note_net_issued", "ux_event_net", "ux_inv_line_net"];
/// P0001 rule (after `toolaah:`) of the issued-invoice guards (api §2: 2024).
pub const INVOICE_ISSUED_RULE: &str = "invoice_issued";
/// `delivery_net.status` that a link may wake.
pub const AWAIT_FIX: &str = "AWAIT_FIX";

/// A fix in integer paise, `rate = mcx + prem`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetFix {
    pub mcx_p: i64,
    pub prem_p: i64,
    pub rate_p: i64,
}

/// The net row under link step 2's lock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockedNet {
    pub status: String,
    pub party_id: i64,
    /// The DO doc id (B1).
    pub do_id: i64,
    /// `net_e4` (> 0 on an extra net).
    pub net_e4: i64,
    /// `petis` (`petis_combined` of the events).
    pub petis: i64,
}

/// The OPEN `net_fix` ask of a net.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenFixAsk {
    pub ask_id: i64,
    /// The stored answer; `None` when not answered yet.
    pub answer: Option<NetFix>,
}

/// B2's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurrentInvoice {
    pub id: i64,
    pub invoice_no: String,
    pub issuer_id: i64,
    /// `None`: unissued (Q-1, "status not ISSUED").
    pub issued_at: Option<UtcTime>,
}

/// The link and bill path statements, each in the caller's txn. The net line INSERT is CR-064's
/// [`InvoiceLineStore`].
pub trait NetLinkStore: InvoiceLineStore {
    /// [`MEMBERS_LOCK_SQL`]: the locked `(id, version)` rows, by id.
    fn lock_members(
        &self,
        tx: &mut Box<dyn Tx>,
        members: &[TradeId],
    ) -> impl Future<Output = Result<Vec<(TradeId, Version)>, Error>> + Send;
    /// [`NET_LOCK_SQL`]; `None` when there is no such net.
    fn lock_net(
        &self,
        tx: &mut Box<dyn Tx>,
        net_id: i64,
    ) -> impl Future<Output = Result<Option<LockedNet>, Error>> + Send;
    /// [`LINK_INSERT_SQL`]; returns the row count.
    fn insert_link(
        &self,
        tx: &mut Box<dyn Tx>,
        net_id: i64,
        root: i64,
    ) -> impl Future<Output = Result<u64, Error>> + Send;
    /// [`LINK_ROOT_SQL`].
    fn link_root(
        &self,
        tx: &mut Box<dyn Tx>,
        net_id: i64,
    ) -> impl Future<Output = Result<Option<i64>, Error>> + Send;
    /// [`FIX_ASK_READ_SQL`]; `None` when the net has no OPEN `net_fix` ask.
    fn open_fix_ask(
        &self,
        tx: &mut Box<dyn Tx>,
        net_id: i64,
    ) -> impl Future<Output = Result<Option<OpenFixAsk>, Error>> + Send;
    /// [`NET_EXTRA_BILLED_CAS_SQL`]; returns the row count.
    fn net_extra_billed_cas(
        &self,
        tx: &mut Box<dyn Tx>,
        net_id: i64,
        fix: NetFix,
    ) -> impl Future<Output = Result<u64, Error>> + Send;
    /// [`FIX_ASK_ANSWER_CAS_SQL`]; returns the row count.
    fn answer_fix_ask(
        &self,
        tx: &mut Box<dyn Tx>,
        ask_id: i64,
        net_id: i64,
    ) -> impl Future<Output = Result<u64, Error>> + Send;
    /// [`DOC_LOCK_SQL`]: `current_ver`; `None` when there is no such doc.
    fn lock_doc(
        &self,
        tx: &mut Box<dyn Tx>,
        doc_id: i64,
    ) -> impl Future<Output = Result<Option<i32>, Error>> + Send;
    /// [`DOC_VERSION_READ_SQL`]: the `doc_version.id`.
    fn read_doc_version(
        &self,
        tx: &mut Box<dyn Tx>,
        doc_id: i64,
        ver: i32,
    ) -> impl Future<Output = Result<Option<i64>, Error>> + Send;
    /// [`INVOICE_LOCK_SQL`] (B2), one statement per call.
    fn lock_current_invoice(
        &self,
        tx: &mut Box<dyn Tx>,
        root: i64,
    ) -> impl Future<Output = Result<Option<CurrentInvoice>, Error>> + Send;
    /// The head: every event in ONE call (one CTE statement, no per-event round trip).
    fn append_events(
        &self,
        tx: &mut Box<dyn Tx>,
        events: Vec<NewEvent>,
    ) -> impl Future<Output = Result<(), Error>> + Send;
}

/// The NET_EXTRA DN request (txn2 §1 B3-B5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetExtraNoteRequest {
    pub net_id: i64,
    pub party_id: i64,
    /// B2 `issuer_id`: the DN series issuer.
    pub issuer_id: i64,
    /// B2 `invoice_no`, a plain copy.
    pub linked_inv_no: String,
    pub net_extra_e4: i64,
    pub fix_rate_p: i64,
    /// N2 exact paise.
    pub amount_p: i64,
    pub source: Source,
}

/// The NET_EXTRA DN seam: `series` (DN, issuer) FOR UPDATE → ISSUED note (`net_kind =
/// 'NET_EXTRA'`, `net_id`, `linked_inv_no`) → `note_number`. Production body:
/// `toolaah_notes::net_settle_note::NetNotes::issue_net_extra` (wired in core-bin). Returns the
/// note id.
pub trait NetExtraNoteSeam: Sync {
    fn issue_net_extra(
        &self,
        tx: &mut Box<dyn Tx>,
        req: &NetExtraNoteRequest,
    ) -> impl Future<Output = Result<i64, Error>> + Send;
}

/// One bill path B call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetBillRequest {
    pub net_id: i64,
    pub party_id: i64,
    /// The DO doc (B1).
    pub do_doc_id: i64,
    /// `delivery_net_invoice.invoice_chain_root_id`.
    pub chain_root_id: i64,
    /// The net extra, 1e-4 kg (> 0).
    pub net_extra_e4: i64,
    pub fix_rate_p: i64,
    pub source: Source,
}

/// What bill path B wrote: exactly one of a line or a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetBillOutcome {
    /// Unissued invoice: one `invoice_line (invoice_id, net_id, amount_p)`.
    Line {
        invoice_id: i64,
        inv_no: String,
        line_id: i64,
        amount_p: i64,
    },
    /// Issued invoice: one NET_EXTRA DN; `invoice` and `invoice_line` untouched.
    NetExtraNote {
        inv_no: String,
        note_id: i64,
        amount_p: i64,
    },
}

impl NetBillOutcome {
    /// The invoice number the events freeze as `inv_no`.
    pub fn inv_no(&self) -> &str {
        match self {
            NetBillOutcome::Line { inv_no, .. } | NetBillOutcome::NetExtraNote { inv_no, .. } => {
                inv_no
            }
        }
    }
}

/// One link (wake) txn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetLinkRequest {
    pub net_id: i64,
    /// `invoice.chain_root_id` of the delivery's invoice chain.
    pub chain_root_id: i64,
    /// The net's member trades (immutable `delivery_net_trade` rows).
    pub members: Vec<TradeId>,
    /// Event time.
    pub at: UtcTime,
}

/// What [`link`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetLinkOutcome {
    /// The link INSERT hit 0 rows and the stored root is this one: nothing else written.
    AlreadyLinked,
    /// Linked only: the net is not `AWAIT_FIX`, or has no answered OPEN `net_fix` ask.
    Linked,
    /// The net CAS hit 0 rows: the link is kept, nothing more written; the caller commits.
    LinkKept,
    /// Woken: billed, ask ANSWERED and `events` EXTRA_BILLED events in one head call.
    Billed { bill: NetBillOutcome, events: usize },
}

/// A refused link or bill, or an error passed through. Every arm leaves the caller to ROLLBACK.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // `Invoice` carries `toolaah_ports::Error` by value.
pub enum NetLinkError {
    /// 3004 `BUSY` (503): B2 returned 0 rows twice (R-3); 0 writes.
    Busy,
    /// 2030 `SHORT_PICK_REFUSED` (409): the ask CAS hit 0 rows.
    Refused,
    /// 2024 `INVOICE_QUERY_GUARD_TRIPPED` (409): `toolaah:invoice_issued`.
    InvoiceIssued,
    /// 500 + alert (9001): a code defect (23505 on a net unique index, overflow, another link
    /// root, a missing row the txn holds).
    Alert(Cow<'static, str>),
    /// Any other error, unchanged.
    Invoice(InvoiceError),
}

impl NetLinkError {
    /// The code number.
    pub fn code(&self) -> u16 {
        match self {
            NetLinkError::Busy => ErrorCode::Busy.num(),
            NetLinkError::Refused => 2030,
            NetLinkError::InvoiceIssued => 2024,
            NetLinkError::Alert(_) => ErrorCode::Internal.num(),
            NetLinkError::Invoice(e) => e.code(),
        }
    }

    /// HTTP status; `None` for a passed-through port error (its own code's status applies).
    pub fn http(&self) -> Option<u16> {
        match self {
            NetLinkError::Busy => Some(503),
            NetLinkError::Refused | NetLinkError::InvoiceIssued => Some(409),
            NetLinkError::Alert(_) => Some(500),
            NetLinkError::Invoice(e) => e.http(),
        }
    }

    /// `true` when wiring must raise an alert.
    pub fn alert(&self) -> bool {
        matches!(self, NetLinkError::Alert(_))
    }
}

/// The api §2 map, the one place an error of this module becomes a refusal. Port errors come in as
/// [`InvoiceError::Port`]; the `Tx` port carries no SQLSTATE, so the adapter's `detail` names the
/// index or rule.
/// - a name in [`ALERT_INDEXES`], or [`InvoiceError::State`] from the net line INSERT (its only
///   unique index is `ux_inv_line_net`), is [`NetLinkError::Alert`];
/// - `toolaah:invoice_issued` is [`NetLinkError::InvoiceIssued`] (2024);
/// - [`InvoiceError::AmountOverflow`] and [`InvoiceError::LineTarget`] are
///   [`NetLinkError::Alert`];
/// - anything else is unchanged.
pub fn map_error(e: InvoiceError) -> NetLinkError {
    match e {
        InvoiceError::Port(p) => {
            let detail = p.detail.as_ref();
            if let Some(index) = ALERT_INDEXES.iter().find(|i| detail.contains(**i)) {
                NetLinkError::Alert(format!("23505 on {index}: {detail}").into())
            } else if detail.contains(&format!("toolaah:{INVOICE_ISSUED_RULE}")) {
                NetLinkError::InvoiceIssued
            } else {
                NetLinkError::Invoice(InvoiceError::Port(p))
            }
        }
        InvoiceError::GuardTripped { rule } if rule == INVOICE_ISSUED_RULE => {
            NetLinkError::InvoiceIssued
        }
        InvoiceError::State(_) => NetLinkError::Alert("23505 on ux_inv_line_net".into()),
        InvoiceError::AmountOverflow => {
            NetLinkError::Alert("net extra amount overflow (N2, R-7)".into())
        }
        InvoiceError::LineTarget => NetLinkError::Alert("net line target".into()),
        other => NetLinkError::Invoice(other),
    }
}

fn port(e: Error) -> NetLinkError {
    map_error(InvoiceError::Port(e))
}

/// txn2 §1 bill path B in the caller's txn; precondition: the caller's net CAS `AWAIT_FIX →
/// EXTRA_BILLED` hit 1 row in this txn. See the module docs for the statement order.
pub async fn bill_path<S: NetLinkStore, N: NetExtraNoteSeam>(
    store: &S,
    notes: &N,
    tx: &mut Box<dyn Tx>,
    req: &NetBillRequest,
) -> Result<NetBillOutcome, NetLinkError> {
    let amount_p = net_extra_amount_paise(req.net_extra_e4, req.fix_rate_p).map_err(map_error)?;
    let ver = store
        .lock_doc(tx, req.do_doc_id)
        .await
        .map_err(port)?
        .ok_or(NetLinkError::Alert("net DO doc is missing".into()))?;
    store
        .read_doc_version(tx, req.do_doc_id, ver)
        .await
        .map_err(port)?
        .ok_or(NetLinkError::Alert("DO doc has no current version".into()))?;
    let invoice = match store
        .lock_current_invoice(tx, req.chain_root_id)
        .await
        .map_err(port)?
    {
        Some(i) => i,
        // R-3: a concurrent supersede; run B2 once more as a new statement.
        None => store
            .lock_current_invoice(tx, req.chain_root_id)
            .await
            .map_err(port)?
            .ok_or(NetLinkError::Busy)?,
    };
    if invoice.issued_at.is_none() {
        let line = NewInvoiceLine {
            invoice_id: invoice.id,
            trade_id: None,
            net_id: Some(req.net_id),
            rate_paise: req.fix_rate_p,
            amount: LineAmount::NetExtraE4(req.net_extra_e4),
        };
        let line_id = write_invoice_line(store, tx, &line)
            .await
            .map_err(map_error)?;
        return Ok(NetBillOutcome::Line {
            invoice_id: invoice.id,
            inv_no: invoice.invoice_no,
            line_id,
            amount_p,
        });
    }
    let note = NetExtraNoteRequest {
        net_id: req.net_id,
        party_id: req.party_id,
        issuer_id: invoice.issuer_id,
        linked_inv_no: invoice.invoice_no.clone(),
        net_extra_e4: req.net_extra_e4,
        fix_rate_p: req.fix_rate_p,
        amount_p,
        source: req.source,
    };
    let note_id = notes.issue_net_extra(tx, &note).await.map_err(port)?;
    Ok(NetBillOutcome::NetExtraNote {
        inv_no: invoice.invoice_no,
        note_id,
        amount_p,
    })
}

/// txn2 §3 link (wake) txn in the caller's txn; see the module docs for the statement order.
pub async fn link<S: NetLinkStore, N: NetExtraNoteSeam>(
    store: &S,
    notes: &N,
    tx: &mut Box<dyn Tx>,
    ctx: &WriteCtx,
    req: &NetLinkRequest,
) -> Result<NetLinkOutcome, NetLinkError> {
    let members = store.lock_members(tx, &req.members).await.map_err(port)?;
    if members.is_empty() || members.len() != req.members.len() {
        return Err(NetLinkError::Alert("a net member trade is missing".into()));
    }
    let net = store
        .lock_net(tx, req.net_id)
        .await
        .map_err(port)?
        .ok_or(NetLinkError::Alert("linked net is missing".into()))?;
    if store
        .insert_link(tx, req.net_id, req.chain_root_id)
        .await
        .map_err(port)?
        == 0
    {
        let stored = store.link_root(tx, req.net_id).await.map_err(port)?;
        return if stored == Some(req.chain_root_id) {
            Ok(NetLinkOutcome::AlreadyLinked)
        } else {
            Err(NetLinkError::Alert(
                format!(
                    "net {} is linked to root {stored:?}, not {}",
                    req.net_id, req.chain_root_id
                )
                .into(),
            ))
        };
    }
    if net.status != AWAIT_FIX {
        return Ok(NetLinkOutcome::Linked);
    }
    let Some(OpenFixAsk {
        ask_id,
        answer: Some(fix),
    }) = store.open_fix_ask(tx, req.net_id).await.map_err(port)?
    else {
        return Ok(NetLinkOutcome::Linked);
    };
    if store
        .net_extra_billed_cas(tx, req.net_id, fix)
        .await
        .map_err(port)?
        != 1
    {
        return Ok(NetLinkOutcome::LinkKept);
    }
    let bill = bill_path(
        store,
        notes,
        tx,
        &NetBillRequest {
            net_id: req.net_id,
            party_id: net.party_id,
            do_doc_id: net.do_id,
            chain_root_id: req.chain_root_id,
            net_extra_e4: net.net_e4,
            fix_rate_p: fix.rate_p,
            source: ctx.source,
        },
    )
    .await?;
    if store
        .answer_fix_ask(tx, ask_id, req.net_id)
        .await
        .map_err(port)?
        != 1
    {
        return Err(NetLinkError::Refused);
    }
    let events: Vec<NewEvent> = members
        .iter()
        .map(|(trade, version)| {
            extra_billed_event(ctx, req, *trade, *version, bill.inv_no(), &net, fix)
        })
        .collect();
    let k = events.len();
    store.append_events(tx, events).await.map_err(port)?;
    Ok(NetLinkOutcome::Billed { bill, events: k })
}

/// The net `EXTRA_BILLED` event of one member, api §6 keys in the U2.63 order: `{"kind":
/// "EXTRA_BILLED","net_id":..,"inv_no":"..","petis_combined":..,"net_e4":..,"rate_paise":..,
/// "fix_p":..}`.
fn extra_billed_event(
    ctx: &WriteCtx,
    req: &NetLinkRequest,
    trade: TradeId,
    version: Version,
    inv_no: &str,
    net: &LockedNet,
    fix: NetFix,
) -> NewEvent {
    let mut event = NewEvent::new(
        req.at,
        ctx.actor.clone(),
        ctx.source,
        EXTRA_BILLED_ACTION,
        "trade",
        trade.get().to_string(),
        version,
    );
    event.msg_id = ctx.msg_id.clone();
    event.after = Some(format!(
        "{{\"kind\":\"{EXTRA_BILLED_KIND}\",\"net_id\":{},\"inv_no\":{},\"petis_combined\":{},\"net_e4\":{},\"rate_paise\":{rate},\"fix_p\":{rate}}}",
        req.net_id,
        json_str(inv_no),
        net.petis,
        net.net_e4,
        rate = fix.rate_p
    ));
    event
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
