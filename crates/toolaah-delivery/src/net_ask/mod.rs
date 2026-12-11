#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing, clippy::float_arithmetic)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! U2.63 M18/M20 net asks for silver DO final sell-side nets: the `net_fix` reply and the net
//! `carry_settle` pick (FR-163; 04-lld/12-delta-v061-txn2.md §2, §4; -api.md §1-§3, §5, §6;
//! -data.md §1; -guards.md §1; -txn.md §1; ADR-017 F8). Net write, then ask.
//!
//! [`NetAsks::fix_reply`] (txn2 §2) takes a fix the caller already parsed (an unparsable reply is
//! 2032 with no claim and no txn): claim before BEGIN (`Done` is the stored first result), 0 the
//! `msg_claim` fence, 1 the plain member read and ONE member lock statement, 2 net FOR UPDATE and
//! the unlocked link read, then by status:
//! - EF with a link: net CAS EF > EB with `fix_*`, the [`NetBill`] seam (bill path B), the m4-pinned
//!   ask CAS to ANSWERED, the seam's outbox rows, `Idem::finish`, one `EXTRA_BILLED` event per
//!   member in ascending trade id, COMMIT.
//! - EF without a link: the m4-pinned answer store ([`fix_answer_json`]) on the OPEN ask,
//!   `Idem::finish`, COMMIT. The net stays EF; the link wake (txn2 §3, U2.64) reads the answer with
//!   [`parse_fix_answer_json`].
//! - PD: the [`NetSettle`] seam (txn2 §5 steps 2-6), the m4-pinned ask CAS, the seam's outbox rows,
//!   `Idem::finish`, the seam's events, COMMIT.
//! - Any other status, a missing net, or an ask that is not the OPEN unanswered `net_fix` ask of this
//!   net: 2030 with 0 writes (a second fix reply is 2030, never 2032).
//!
//! [`NetAsks::pick`] (txn2 §4): claim, 0 fence (WA), 1 members, 2 the 2031 pre-check through
//! [`NetMemberRates`] (price diff), 3 net CAS SP > CF / PD (the CAS takes the net row lock), 3b
//! `p_rem` (<= 0 is 500 + alert), 4 the ASK `series` (price diff), 5 the m4-pinned `carry_settle`
//! ask CAS, 6 the `net_fix` ask INSERT (0 rows is 500 + alert, m3) and its M22 `wa_reply` row
//! (price diff), 7 `Idem::finish`, 8 one `SHORT_CARRY_FWD` event per member (carry), COMMIT.
//!
//! Every net and ask UPDATE is a compare-and-set; every ask UPDATE pins `kind` and
//! `payload->>'net_id'` (m4). Errors from this unit's statements go through [`map_error`] (api §2);
//! seam errors pass through unchanged. Every error path drops the txn uncommitted. K events are K
//! `Ledger::append` calls, the last calls before COMMIT (the port has no batch head CTE).

mod error;
mod events;
mod flow;
mod seam;
mod sql;

pub use error::{
    ALERT_INDEXES, ALERT_PREFIX, INVOICE_ISSUED_RULE, NET_IMMUT_CODE, NET_IMMUT_NAME,
    NET_IMMUT_PREFIX, NET_IMMUT_RULE, NetAskError, map_error,
};
pub use events::{
    NO_INVOICE, NetEventKeys, fix_answer_json, net_extra_billed_event, net_short_carry_fwd_event,
    parse_fix_answer_json,
};
pub use flow::{NetAsks, NetFixOutcome, NetFixReq, NetPickKind, NetPickReq};
pub use seam::{
    Fix, NetBill, NetBillOutcome, NetMember, NetMemberRates, NetRow, NetSettle, NetSettleOutcome,
};
pub use sql::*;

pub use crate::carry_settle_ask::{PickChannel, StepMode};

/// Fix reply, EF with a link, in `contracts/sql/lock_order.txt` slot names (txn2 §2; do not
/// re-sequence). The fence, the ONE member lock, net FOR UPDATE, the net CAS EF > EB, then the
/// [`NetBill`] steps as the U2.64 contract: `doc` FOR UPDATE, the current `doc_version` (a read,
/// listed for the contract), `invoice` FOR UPDATE, then the line (at `invoice`) or `series`, `note`,
/// `note_number`. Then the ask CAS, the seam's outbox rows and the events at `ledger_head`.
/// `Idem::finish` updates the `msg_claim` row the fence holds.
pub const FIX_LINK_PATH: &[(&str, StepMode)] = &[
    ("msg_claim", StepMode::ForUpdate),
    ("trade", StepMode::ForUpdate),
    ("delivery_net", StepMode::ForUpdate),
    ("delivery_net", StepMode::Update),
    ("doc", StepMode::ForUpdate),
    ("doc_version", StepMode::ForUpdate),
    ("invoice", StepMode::ForUpdate),
    ("series", StepMode::ForUpdate),
    ("note", StepMode::Insert),
    ("note_number", StepMode::Insert),
    ("ask", StepMode::Update),
    ("outbox", StepMode::Insert),
    ("ledger_head", StepMode::Append),
];

/// Fix reply, EF without a link: fence, members, net FOR UPDATE, the answer store. No net write,
/// no outbox row, no event.
pub const FIX_STORE_PATH: &[(&str, StepMode)] = &[
    ("msg_claim", StepMode::ForUpdate),
    ("trade", StepMode::ForUpdate),
    ("delivery_net", StepMode::ForUpdate),
    ("ask", StepMode::Update),
];

/// Fix reply on PD: fence, members, net FOR UPDATE, then the [`NetSettle`] steps (net CAS PD > ST,
/// the N1 stamp on the member rows step 1 already holds, `series`, `note`, `note_number`), the ask
/// CAS, the seam's outbox rows and events. The `trade` UPDATE takes no new lock: the rows are held
/// since step 1, so it is not a lock-order step.
pub const FIX_SETTLE_PATH: &[(&str, StepMode)] = &[
    ("msg_claim", StepMode::ForUpdate),
    ("trade", StepMode::ForUpdate),
    ("delivery_net", StepMode::ForUpdate),
    ("delivery_net", StepMode::Update),
    ("trade", StepMode::Update),
    ("series", StepMode::ForUpdate),
    ("note", StepMode::Insert),
    ("note_number", StepMode::Insert),
    ("ask", StepMode::Update),
    ("outbox", StepMode::Insert),
    ("ledger_head", StepMode::Append),
];

/// Carry pick, WA arm: fence, members, net CAS SP > CF, `carry_settle` ask CAS, the events.
pub const PICK_CARRY_WA_PATH: &[(&str, StepMode)] = &[
    ("msg_claim", StepMode::ForUpdate),
    ("trade", StepMode::ForUpdate),
    ("delivery_net", StepMode::Update),
    ("ask", StepMode::Update),
    ("ledger_head", StepMode::Append),
];

/// Carry pick, UI arm: [`PICK_CARRY_WA_PATH`] without the step 0 fence.
pub const PICK_CARRY_UI_PATH: &[(&str, StepMode)] = &[
    ("trade", StepMode::ForUpdate),
    ("delivery_net", StepMode::Update),
    ("ask", StepMode::Update),
    ("ledger_head", StepMode::Append),
];

/// Price-diff pick, WA arm: fence, members, net CAS SP > PD, the ASK series upsert, lock and bump,
/// the `carry_settle` ask CAS, the `net_fix` ask INSERT and its `wa_reply` row. No event.
pub const PICK_PRICE_DIFF_WA_PATH: &[(&str, StepMode)] = &[
    ("msg_claim", StepMode::ForUpdate),
    ("trade", StepMode::ForUpdate),
    ("delivery_net", StepMode::Update),
    ("series", StepMode::Insert),
    ("series", StepMode::ForUpdate),
    ("series", StepMode::Update),
    ("ask", StepMode::Update),
    ("ask", StepMode::Insert),
    ("outbox", StepMode::Insert),
];

/// Price-diff pick, UI arm: [`PICK_PRICE_DIFF_WA_PATH`] without the step 0 fence.
pub const PICK_PRICE_DIFF_UI_PATH: &[(&str, StepMode)] = &[
    ("trade", StepMode::ForUpdate),
    ("delivery_net", StepMode::Update),
    ("series", StepMode::Insert),
    ("series", StepMode::ForUpdate),
    ("series", StepMode::Update),
    ("ask", StepMode::Update),
    ("ask", StepMode::Insert),
    ("outbox", StepMode::Insert),
];
