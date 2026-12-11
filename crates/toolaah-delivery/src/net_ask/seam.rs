//! The U2.64 seams of the fix reply and the pick: bill path B (txn2 §1), settle (txn2 §5 steps 2-6)
//! and the FR-159 own booked rate check (api §1 2031). This unit ships the traits only; wiring
//! implements them. Each runs in the caller's `Tx`, never commits, rolls back or opens a txn, and
//! never touches `ask`, `outbox`, `msg_claim` or `ledger_head`: it returns its events and outbox
//! rows so that the caller writes them at their F8 slots.

use async_trait::async_trait;
use toolaah_ports::{Error, NewEvent, Tx, UtcTime, WriteCtx};
use toolaah_types::{Money, TradeId, Version};

/// A fix in integer paise: `(fix_mcx_p, fix_prem_p, fix_rate_p)`, `rate = mcx + prem`.
pub type Fix = (Money, Money, Money);

/// The net row as the caller read it under its lock; every field is immutable
/// (`trg_dn_transition`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetRow {
    /// `delivery_net.id`.
    pub id: i64,
    /// `net_e4` (> 0 extra, < 0 short).
    pub net_e4: i64,
    /// `petis` of the whole net.
    pub petis: i64,
    /// `w_e4` of the whole net.
    pub w_e4: i64,
    /// `delivery_net_invoice.invoice_chain_root_id`, read unlocked; `None` when not linked.
    pub link: Option<i64>,
}

/// One member trade, locked by the caller's one member lock statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetMember {
    pub trade_id: TradeId,
    /// The trade's version as locked; the event `version`.
    pub version: Version,
}

/// What bill path B did after the EF > EB net CAS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetBillOutcome {
    /// Unissued invoice: one `invoice_line (net_id)`. `inv_no` is that invoice's number.
    Line { inv_no: String },
    /// Issued invoice: one NET_EXTRA DN. `inv_no` is the linked invoice's number; the note's
    /// events and `(kind, payload JSON)` outbox rows are for the caller to write.
    NetExtraNote {
        inv_no: String,
        events: Vec<NewEvent>,
        outbox: Vec<(String, String)>,
    },
}

/// Bill path B (txn2 §1 B1-B5, U2.64), called only after the EF > EB net CAS hit 1 row.
///
/// F8 slots: `doc` FOR UPDATE → `doc_version` (read) → `invoice` FOR UPDATE, then either the
/// `invoice_line` INSERT or `series` FOR UPDATE → `note` → `note_number`. All after
/// `delivery_net` and before the caller's `ask` CAS.
#[async_trait]
pub trait NetBill: Send + Sync {
    /// Bills `net` at `fix` and reports how.
    async fn bill(
        &self,
        tx: &mut Box<dyn Tx>,
        ctx: &WriteCtx,
        at: UtcTime,
        net: &NetRow,
        fix: Fix,
    ) -> Result<NetBillOutcome, Error>;
}

/// What settle did on a PRICE_DIFF_AWAIT_FIX net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetSettleOutcome {
    /// The PD > ST net CAS hit 0 rows (2030).
    Refused,
    /// A member has no integer-paise own booked rate (2031).
    RateIncomplete,
    /// Settled: the K `SHORT_PRICE_DIFF` events (and the note's) and the outbox rows to write.
    Settled {
        events: Vec<NewEvent>,
        outbox: Vec<(String, String)>,
    },
}

/// Settle (txn2 §5 steps 2-6, U2.64): PD > ST net CAS with the fix, `p_rem`, M38 `wr`, the N1
/// stamp on the members, and the NET_SHORT note when the amount is not 0.
///
/// F8 slots: `delivery_net` UPDATE → `trade` UPDATE (rows the caller already holds) → `series` FOR
/// UPDATE → `note` → `note_number`. All before the caller's `ask` CAS.
#[async_trait]
pub trait NetSettle: Send + Sync {
    /// Settles `net` with its locked `members` at `fix`.
    async fn settle(
        &self,
        tx: &mut Box<dyn Tx>,
        ctx: &WriteCtx,
        at: UtcTime,
        net: &NetRow,
        members: &[NetMember],
        fix: Fix,
    ) -> Result<NetSettleOutcome, Error>;
}

/// The FR-159 own booked rate of every member (the 2031 pre-check of a price-diff pick).
///
/// F8 slots: none; plain reads under the caller's member lock.
#[async_trait]
pub trait NetMemberRates: Send + Sync {
    /// `true` when every member has its integer-paise own booked rate.
    async fn all_present(&self, tx: &mut Box<dyn Tx>, members: &[NetMember])
    -> Result<bool, Error>;
}
