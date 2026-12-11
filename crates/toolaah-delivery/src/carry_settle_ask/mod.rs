#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing, clippy::float_arithmetic)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]
//! U2.56 M18 carry-or-settle: the OPEN `carry_settle` ask on a final short and the LKS Delivery
//! pick (FR-56, FR-158, FR-159, FR-162; 04-lld/10-delta-v053-txn.md §2, §3; ADR-020 §6).
//!
//! - [`SqlCarrySettleAskHook`] implements the U1.41 `CarrySettleAskHook` seam in SQL (txn.md §3):
//!   in the caller's transaction, after its trade lock, it locks the ASK `series` row, inserts the
//!   OPEN ask (one per trade, index from 0210) and inserts the M22 `wa_reply` outbox row only when it
//!   inserted the ask. It never stamps `closed_short_at`, never writes a note or an event, and never
//!   commits.
//! - [`expire_carry_settle_ask_on_fill`] is the only per-trade EXPIRED writer for this kind; every
//!   other ask-expiry statement must carry [`ASK_EXPIRY_EXCLUDE_CARRY_SETTLE`] (txn.md §3 M2,
//!   CR-063), so neither a `carry_settle` nor a `net_fix` ask expires by age.
//! - [`CarrySettlePicks::settle`] and [`CarrySettlePicks::carry`] run the pick in the txn.md §2
//!   order and refuse with [`ShortPickError::Refused`] (2030 `SHORT_PICK_REFUSED`, 409) with zero
//!   writes. A same-key replay is the stored NFR-17 200. The settle stamp is the CR-034 call and the
//!   FR-127 note is the U2.57 [`ShortSettleNote`] seam; the FR-162 events come from
//!   `extra_short_settlement`. This unit never emits `EXTRA_BILLED` (CR-037 does).
//!
//! F8 order (ADR-020 §6, `contracts/sql/lock_order.txt`): settle is
//! `msg_claim → trade → series → note → note_number → ask → outbox → ledger_head`; carry is
//! `msg_claim → trade → ask → ledger_head`; the UI picks drop the `msg_claim` fence. No path takes
//! `FOR UPDATE` on `ask`, and `Ledger::append` is the last call before COMMIT.

mod hook;
mod picks;

pub use hook::{
    ASK_EXPIRY_EXCLUDE_CARRY_SETTLE, ASK_INSERT_SQL, ASK_OPEN_EXISTS_SQL, ASK_OUTBOX_SQL,
    ASK_SERIES_BUMP_SQL, ASK_SERIES_LOCK_SQL, ASK_SERIES_UPSERT_SQL,
    EXPIRE_CARRY_SETTLE_ASK_ON_FILL_SQL, SqlCarrySettleAskHook, expire_carry_settle_ask_on_fill,
    format_q_no,
};
pub use picks::{
    ASK_ANSWER_CAS_SQL, ASK_OPEN_READ_SQL, CarrySettlePicks, MSG_CLAIM_FENCE_SQL, NOTE_OUTBOX_SQL,
    PENDING_READ_SQL, PickChannel, PickReq, SettleClient, SettleRates, ShortPickError,
    ShortSettleIssue, ShortSettleNote, ShortSettleNoteOutcome, TRADE_LOCK_SQL,
};

/// Mode of one step on an F8 path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepMode {
    ForUpdate,
    Insert,
    Update,
    /// The ledger head append (`Ledger::append`).
    Append,
}

/// Settle, WA arm, in `contracts/sql/lock_order.txt` slot names (txn.md §2; do not re-sequence).
/// Step 0 is the `msg_claim` fence, step 1 the trade lock and step 3 the CR-034 stamp on the locked
/// row. `series`, `note` and `note_number` are the U2.57 note (ADR-020 §6; absent on a zero diff).
/// The `ask` CAS, the note's `outbox` rows, then the FR-162 and note events at `ledger_head`.
/// `Idem::finish` (step 7) updates the `msg_claim` row the fence already holds; the step 2 reads of
/// `ask` and `trade_delivery_v` take no lock.
pub const SETTLE_WA_PATH: &[(&str, StepMode)] = &[
    ("msg_claim", StepMode::ForUpdate),
    ("trade", StepMode::ForUpdate),
    ("trade", StepMode::Update),
    ("series", StepMode::ForUpdate),
    ("note", StepMode::Insert),
    ("note_number", StepMode::Insert),
    ("ask", StepMode::Update),
    ("outbox", StepMode::Insert),
    ("ledger_head", StepMode::Append),
];

/// Settle, UI arm: [`SETTLE_WA_PATH`] without the step 0 `msg_claim` fence.
pub const SETTLE_UI_PATH: &[(&str, StepMode)] = &[
    ("trade", StepMode::ForUpdate),
    ("trade", StepMode::Update),
    ("series", StepMode::ForUpdate),
    ("note", StepMode::Insert),
    ("note_number", StepMode::Insert),
    ("ask", StepMode::Update),
    ("outbox", StepMode::Insert),
    ("ledger_head", StepMode::Append),
];

/// Carry, WA arm: fence, trade lock, `ask` CAS, `SHORT_CARRY_FWD` at `ledger_head`. No stamp, no
/// note, no outbox row.
pub const CARRY_WA_PATH: &[(&str, StepMode)] = &[
    ("msg_claim", StepMode::ForUpdate),
    ("trade", StepMode::ForUpdate),
    ("ask", StepMode::Update),
    ("ledger_head", StepMode::Append),
];

/// Carry, UI arm: [`CARRY_WA_PATH`] without the step 0 `msg_claim` fence.
pub const CARRY_UI_PATH: &[(&str, StepMode)] = &[
    ("trade", StepMode::ForUpdate),
    ("ask", StepMode::Update),
    ("ledger_head", StepMode::Append),
];

/// The ask hook inside the caller's final-short transaction (txn.md §3). The caller holds the
/// `trade` lock (step 0 here); the hook upserts and locks the ASK `series` row, moves it on only
/// when it will insert, inserts the OPEN ask and the M22 outbox row. The OPEN-ask check before the
/// insert is a plain read.
pub const ASK_OPEN_PATH: &[(&str, StepMode)] = &[
    ("trade", StepMode::ForUpdate),
    ("series", StepMode::Insert),
    ("series", StepMode::ForUpdate),
    ("series", StepMode::Update),
    ("ask", StepMode::Insert),
    ("outbox", StepMode::Insert),
];
