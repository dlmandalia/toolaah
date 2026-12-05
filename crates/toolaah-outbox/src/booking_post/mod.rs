//! U2.47 M09+M21+M22 booking_post state machine (04-lld/08-delta-v042-txn.md §1-6; -table.md §2;
//! -api.md §1, §4; -data.md §1-2; 02-prd-booking FR-142..FR-148).
//!
//! A confirmed booking is posted to the LKS group through one `booking_post` row and its `outbox`
//! rows of kind `booking_post`. The txns live in [`txn`], one module per LLD txn; each takes `&mut`
//! to its txn handle and runs in F8 order (`contracts/sql/lock_order.txt`). The logic runs against
//! the [`BookingPostStore`] seam; [`MemBookingPostStore`] is its in-memory impl. The Postgres form
//! of every txn is the `pg` module of the same file (feature `postgres`), checked by the source lints
//! in `tests/booking_post/` and run by U3.28.
//!
//! Open values decided here (U2.47 spec, Assumptions):
//! - Codes 2014-2018 are `BookingPostError::code_num` numbers from 04-lld/00-error-codes-2.md; the
//!   `ErrorCode` enum has no variants for them and `contracts/**` is not owned here.
//! - `BullionPinned` (2015, 00-error-codes-2.md) is the allowlist refusal (T6 mirror); -api.md §4
//!   lists no variant for it.
//! - The FR-88 note of a hold is a row the store records; the Postgres form is a `wa_reply` outbox row.
//! - The FR-2 event of an edge is recorded by the store with the CAS; under Postgres it is appended
//!   by the ledger writer at the `ledger_head` slot.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]

mod mem;
pub mod txn;

#[path = "../handoff/booking_post/mod.rs"]
pub mod handoff;

use std::fmt;

use async_trait::async_trait;
use toolaah_clock::{IstDate, UtcTime};
use toolaah_ports::ErrorCode;
use toolaah_types::{AskId, OutboxId, TradeId, Version};

pub use mem::{
    AlertRow, AskRow, AskState, BULLION_JID, BpEvent, MemBookingPostStore, MemData, MemTxn,
    NoteRow, TradeRow,
};
pub use txn::startup::{GUARD_TRIGGERS, check_guards};

/// The `outbox.kind` of a booking post row (contracts/sql/0204_booking_post.sql).
pub const KIND: &str = "booking_post";

/// Id of a `booking_post` row (-data.md §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BookingPostId(i64);

impl BookingPostId {
    /// Wraps a raw `bigint` id.
    pub const fn new(id: i64) -> BookingPostId {
        BookingPostId(id)
    }

    /// Returns the raw `bigint` id.
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// `booking_post.state` (-data.md §1). There is no `NEW` state (R3-3c).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BpState {
    /// Intent committed; the group message is being sent.
    Sending,
    /// Acked, but F6 or `dup_key` changed: an ask is open.
    Acked,
    /// The lease expired or the sender reported `/unknown`; never resent automatically.
    SendUnknown,
    /// Acked and the trade is written. Final.
    Posted,
    /// Third pre-send failure or classify-fail; waits for the clerk.
    HeldUnposted,
    /// Dropped by the clerk. Final.
    Dropped,
}

impl BpState {
    /// The SQL value.
    pub const fn as_str(self) -> &'static str {
        match self {
            BpState::Sending => "SENDING",
            BpState::Acked => "ACKED",
            BpState::SendUnknown => "SEND_UNKNOWN",
            BpState::Posted => "POSTED",
            BpState::HeldUnposted => "HELD_UNPOSTED",
            BpState::Dropped => "DROPPED",
        }
    }

    /// Parses the SQL value.
    pub fn parse(s: &str) -> Option<BpState> {
        Some(match s {
            "SENDING" => BpState::Sending,
            "ACKED" => BpState::Acked,
            "SEND_UNKNOWN" => BpState::SendUnknown,
            "POSTED" => BpState::Posted,
            "HELD_UNPOSTED" => BpState::HeldUnposted,
            "DROPPED" => BpState::Dropped,
            _ => return None,
        })
    }

    /// POSTED and DROPPED: a repeat is an NFR-17 replay, never an edge (L2).
    pub const fn is_final(self) -> bool {
        matches!(self, BpState::Posted | BpState::Dropped)
    }

    /// Whether `self -> to` is in the -table.md §2 edge set (T3 allow-list).
    pub const fn edge_allowed(self, to: BpState) -> bool {
        use BpState::*;
        matches!(
            (self, to),
            (
                Sending,
                Sending | Acked | SendUnknown | Posted | HeldUnposted
            ) | (Acked, Acked | Posted)
                | (SendUnknown, Sending | Acked | Posted | Dropped)
                | (HeldUnposted, Sending | Acked | Posted | Dropped)
        )
    }
}

/// States an ack or human-ack may post or park from (txn §3).
pub const ACKABLE: [BpState; 4] = [
    BpState::Sending,
    BpState::SendUnknown,
    BpState::HeldUnposted,
    BpState::Acked,
];

/// `outbox.state` values a `booking_post` row uses (-data.md §1; T2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutboxState {
    /// Waiting for the handoff.
    New,
    /// Handed out until `claim_until`.
    Claimed,
    /// Acked. Terminal.
    Done,
    /// Lease expired or `/unknown`. Terminal except `UNKNOWN -> DONE` on a late ack (R2-1).
    Unknown,
    /// Definitive pre-send failure. Terminal.
    FailedPresend,
    /// Superseded, classify-failed or dropped. Terminal.
    Retired,
}

impl OutboxState {
    /// The SQL value.
    pub const fn as_str(self) -> &'static str {
        match self {
            OutboxState::New => "NEW",
            OutboxState::Claimed => "CLAIMED",
            OutboxState::Done => "DONE",
            OutboxState::Unknown => "UNKNOWN",
            OutboxState::FailedPresend => "FAILED_PRESEND",
            OutboxState::Retired => "RETIRED",
        }
    }

    /// Parses the SQL value.
    pub fn parse(s: &str) -> Option<OutboxState> {
        Some(match s {
            "NEW" => OutboxState::New,
            "CLAIMED" => OutboxState::Claimed,
            "DONE" => OutboxState::Done,
            "UNKNOWN" => OutboxState::Unknown,
            "FAILED_PRESEND" => OutboxState::FailedPresend,
            "RETIRED" => OutboxState::Retired,
            _ => return None,
        })
    }

    /// Whether `self -> to` is allowed by T2 (`trg_outbox_bp_no_requeue`); same-state updates are.
    pub const fn edge_allowed(self, to: OutboxState) -> bool {
        use OutboxState::*;
        matches!(
            (self, to),
            (New, New | Claimed | Retired)
                | (Claimed, Claimed | Done | Unknown | FailedPresend | Retired)
                | (Unknown, Done)
        )
    }
}

/// `booking_post.ack_kind` (FR-143).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AckKind {
    /// The sending device acked (`/ack`).
    Device,
    /// The clerk saw the message in the LKS group (FR-148).
    Clerk,
}

/// `booking_alert.kind` (-data.md §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlertKind {
    /// HELD_UNPOSTED.
    Held,
    /// SEND_UNKNOWN.
    SendUnknown,
    /// Outbox row still NEW 60 s after it was created (G7-8).
    Unhanded60s,
}

impl AlertKind {
    /// The SQL value.
    pub const fn as_str(self) -> &'static str {
        match self {
            AlertKind::Held => "held",
            AlertKind::SendUnknown => "send_unknown",
            AlertKind::Unhanded60s => "unhanded_60s",
        }
    }
}

/// One committed `booking_post` row (-data.md §1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookingPost {
    pub id: BookingPostId,
    pub idem_key: String,
    pub dup_key: Vec<u8>,
    pub dup_seq: u32,
    pub state: BpState,
    pub auto_attempts: u8,
    pub manual_resends: u32,
    pub attempt_seq: u32,
    pub chat_jid: String,
    /// Frozen at confirm from `Clock::today_ist` (FR-142, P11).
    pub trade_day: IstDate,
    pub payload: String,
    pub ack_kind: Option<AckKind>,
    pub ack_outbox_id: Option<OutboxId>,
    pub acked_by: Option<String>,
    pub ack_at: Option<UtcTime>,
    pub seen_in_group: Option<bool>,
    pub version: Version,
    pub created_at: UtcTime,
    pub posted_at: Option<UtcTime>,
}

/// One `outbox` row of kind `booking_post` (-data.md §1; 0012 `due_at` is `not_before`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxRow {
    pub id: OutboxId,
    pub booking_post_id: BookingPostId,
    pub attempt_no: u32,
    pub idem_key: String,
    pub state: OutboxState,
    pub not_before: UtcTime,
    pub claim_until: Option<UtcTime>,
    pub created_at: UtcTime,
}

/// A `booking_post` insert (txn §2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewBookingPost {
    pub idem_key: String,
    pub dup_key: Vec<u8>,
    pub chat_jid: String,
    pub payload: String,
    pub trade_day: IstDate,
}

/// An `outbox` insert of kind `booking_post` (T1: parent SENDING, `attempt_no = attempt_seq`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewOutbox {
    pub booking_post_id: BookingPostId,
    pub attempt_no: u32,
    pub idem_key: String,
    pub not_before: UtcTime,
}

/// The ack columns an ack or human-ack sets (FR-143, FR-148).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AckInfo {
    pub kind: AckKind,
    /// Device acks: the acked outbox row.
    pub outbox_id: Option<OutboxId>,
    /// Clerk acks: the session user.
    pub acked_by: Option<String>,
    pub at: UtcTime,
    /// Clerk acks: `true`.
    pub seen_in_group: Option<bool>,
}

/// One CAS on `booking_post`: the target state and the columns it changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BpPatch {
    pub to: BpState,
    pub auto_attempts: Option<u8>,
    pub manual_resends: Option<u32>,
    pub attempt_seq: Option<u32>,
    pub dup_seq: Option<u32>,
    pub ack: Option<AckInfo>,
    pub posted_at: Option<UtcTime>,
}

impl BpPatch {
    /// A patch that only moves the state.
    pub const fn to(to: BpState) -> BpPatch {
        BpPatch {
            to,
            auto_attempts: None,
            manual_resends: None,
            attempt_seq: None,
            dup_seq: None,
            ack: None,
            posted_at: None,
        }
    }
}

/// U2.47 code `BOOKING_POST_STATE` (04-lld/00-error-codes-2.md, 2014).
pub const CODE_STATE: u16 = 2014;
/// U2.47 code `BULLION_JID_PINNED` (04-lld/00-error-codes-2.md, 2015).
pub const CODE_BULLION_PINNED: u16 = 2015;
/// U2.47 code `CLERK_SEEN_REQUIRED` (04-lld/00-error-codes-2.md, 2016).
pub const CODE_SEEN_REQUIRED: u16 = 2016;
/// U2.47 code `BOOKING_GUARD_TRIPPED` (04-lld/00-error-codes-2.md, 2017).
pub const CODE_GUARD: u16 = 2017;
/// U2.47 code `FAIL_NOT_PRESEND` (04-lld/00-error-codes-2.md, 2018).
pub const CODE_NOT_PRESEND: u16 = 2018;

/// Error of every booking_post fn (-api.md §4). Every `Err` comes with 0 writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BookingPostError {
    /// The row is not in a state the action allows, or the recheck failed (2014, L7).
    State { cur: BpState },
    /// `expected_version` is stale (2001 VERSION_STALE).
    Version,
    /// Mark-sent without `seen_in_group = true` (2016, FR-149).
    SeenRequired,
    /// `/fail` class not in `gowa_presend_class`, or not definitive (2018, L5).
    NotPresend,
    /// A T1-T7 guard or its mirror tripped; the name is the trigger rule or trigger (2017).
    Guard(&'static str),
    /// Allowlist removal of `fr60_bullion_jid` while a row is live (2015, T6).
    BullionPinned,
    /// Database failure: 3001, 3004, 3005 or 3006 (or 9001 for anything unmapped).
    Db(ErrorCode),
    /// ACKED + ask on an F6 or `dup_key` conflict; Ok-side at HTTP (200), here for handler mapping.
    F6Conflict { ask_id: AskId },
}

impl BookingPostError {
    /// The problem `code_num`. 2014-2018 are the numbers in 04-lld/00-error-codes-2.md (no
    /// `ErrorCode` variants exist for them); `F6Conflict` is 2002 DUPLICATE_HELD, "ask opened".
    pub const fn code_num(&self) -> u16 {
        match self {
            BookingPostError::State { .. } => CODE_STATE,
            BookingPostError::Version => ErrorCode::VersionStale.num(),
            BookingPostError::SeenRequired => CODE_SEEN_REQUIRED,
            BookingPostError::NotPresend => CODE_NOT_PRESEND,
            BookingPostError::Guard(_) => CODE_GUARD,
            BookingPostError::BullionPinned => CODE_BULLION_PINNED,
            BookingPostError::Db(code) => code.num(),
            BookingPostError::F6Conflict { .. } => ErrorCode::DuplicateHeld.num(),
        }
    }
}

impl fmt::Display for BookingPostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BookingPostError::State { cur } => write!(f, "booking_post state {}", cur.as_str()),
            BookingPostError::Version => f.write_str("booking_post version stale"),
            BookingPostError::SeenRequired => f.write_str("seen_in_group required"),
            BookingPostError::NotPresend => f.write_str("fail class not presend"),
            BookingPostError::Guard(name) => write!(f, "booking guard {name}"),
            BookingPostError::BullionPinned => f.write_str("bullion jid pinned"),
            BookingPostError::Db(code) => write!(f, "database {code}"),
            BookingPostError::F6Conflict { ask_id } => {
                write!(f, "f6 conflict, ask {}", ask_id.get())
            }
        }
    }
}

impl std::error::Error for BookingPostError {}

/// Shorthand for every booking_post result.
pub type BpResult<T> = Result<T, BookingPostError>;

/// Storage the booking_post txns run on. Every `Err` leaves stored rows unchanged; writes made
/// through a txn handle become visible only at `commit`. `txn_now` is fixed at BEGIN (`now()`),
/// `clock_timestamp` advances (`clock_timestamp()`); leases and the sweeper use the latter (R2-4).
#[async_trait]
pub trait BookingPostStore: Send + Sync {
    /// Txn handle: one BEGIN .. COMMIT.
    type Txn: Send;

    /// BEGIN (3001 if not streaming).
    async fn begin(&self) -> BpResult<Self::Txn>;
    /// COMMIT; on `Err` nothing is written.
    async fn commit(&self, tx: Self::Txn) -> BpResult<()>;
    /// `now()`: the time at BEGIN.
    fn txn_now(&self, tx: &Self::Txn) -> UtcTime;
    /// `clock_timestamp()`: the time of the call.
    fn clock_timestamp(&self) -> UtcTime;

    /// `SAVEPOINT name`.
    async fn savepoint(&self, tx: &mut Self::Txn, name: &'static str) -> BpResult<()>;
    /// `ROLLBACK TO SAVEPOINT name`: drops the writes since it; locks taken before it stay.
    async fn rollback_to(&self, tx: &mut Self::Txn, name: &'static str) -> BpResult<()>;
    /// `RELEASE SAVEPOINT name`.
    async fn release(&self, tx: &mut Self::Txn, name: &'static str) -> BpResult<()>;

    /// Unlocked read by `idem_key`.
    async fn bp_by_idem(&self, tx: &mut Self::Txn, idem_key: &str)
    -> BpResult<Option<BookingPost>>;
    /// Unlocked read of the live row (`state <> 'DROPPED'`) holding `(dup_key, dup_seq)`.
    async fn bp_by_dup(
        &self,
        tx: &mut Self::Txn,
        dup_key: &[u8],
        dup_seq: u32,
    ) -> BpResult<Option<BookingPost>>;
    /// Inserts a `SENDING` row with `attempt_seq = 1` and its FR-2 event; `None` on 23505
    /// (`idem_key`, `uq_bp_dup` or T5).
    async fn insert_bp(
        &self,
        tx: &mut Self::Txn,
        new: NewBookingPost,
    ) -> BpResult<Option<BookingPostId>>;
    /// `booking_post FOR NO KEY UPDATE` (L9).
    async fn lock_bp(&self, tx: &mut Self::Txn, id: BookingPostId)
    -> BpResult<Option<BookingPost>>;
    /// CAS `WHERE id AND state IN (from) AND version`, `version + 1`, one FR-2 event. `None` when 0
    /// rows match; `Guard("bp_edge")` for an edge outside -table.md §2 (T3).
    async fn cas(
        &self,
        tx: &mut Self::Txn,
        id: BookingPostId,
        from: &[BpState],
        version: Version,
        patch: BpPatch,
    ) -> BpResult<Option<BookingPost>>;
    /// `booking_post FOR SHARE` on every live row (not POSTED/DROPPED); returns their ids.
    async fn share_live(&self, tx: &mut Self::Txn) -> BpResult<Vec<BookingPostId>>;

    /// Unlocked outbox read; `None` if missing or not of kind `booking_post`.
    async fn outbox_row(&self, tx: &mut Self::Txn, id: OutboxId) -> BpResult<Option<OutboxRow>>;
    /// Inserts a `NEW` row (T1: parent SENDING, `attempt_no = attempt_seq`, same `idem_key`).
    async fn insert_outbox(&self, tx: &mut Self::Txn, new: NewOutbox) -> BpResult<OutboxId>;
    /// Moves row `id` from one of `from` to `to` (T2); `claim_until` is set when given. `false`
    /// when 0 rows match.
    async fn set_outbox(
        &self,
        tx: &mut Self::Txn,
        id: OutboxId,
        from: &[OutboxState],
        to: OutboxState,
        claim_until: Option<UtcTime>,
    ) -> BpResult<bool>;
    /// Live rows (`NEW`/`CLAIMED`) of `idem_key` other than `except` to `RETIRED`; returns the count.
    async fn retire_live(
        &self,
        tx: &mut Self::Txn,
        idem_key: &str,
        except: Option<OutboxId>,
    ) -> BpResult<u64>;
    /// `CLAIMED` rows with `claim_until < before`.
    async fn expired_claims(&self, tx: &mut Self::Txn, before: UtcTime)
    -> BpResult<Vec<OutboxRow>>;
    /// `NEW` rows with `created_at < before`.
    async fn unhanded(&self, tx: &mut Self::Txn, before: UtcTime) -> BpResult<Vec<OutboxRow>>;
    /// Whether `class` is in `gowa_presend_class` (L5).
    async fn presend_class(&self, tx: &mut Self::Txn, class: &str) -> BpResult<bool>;

    /// F6 plus `dup_key` revalidation, excluding `trade.booking_post_id = bp.id`: `true` on conflict.
    async fn conflict(&self, tx: &mut Self::Txn, bp: &BookingPost) -> BpResult<bool>;
    /// The trade of `bp`, if posted.
    async fn trade_of(&self, tx: &mut Self::Txn, bp: BookingPostId) -> BpResult<Option<TradeId>>;
    /// Inserts the trade of a POSTED `bp` with its `trade_day` (T4); `None` on 23505.
    async fn insert_trade(&self, tx: &mut Self::Txn, bp: &BookingPost)
    -> BpResult<Option<TradeId>>;
    /// The allocation and series steps of a new trade at their F8 slot.
    async fn allocate(&self, tx: &mut Self::Txn, trade: TradeId) -> BpResult<()>;

    /// The OPEN ask of `bp`.
    async fn open_ask(&self, tx: &mut Self::Txn, bp: BookingPostId) -> BpResult<Option<AskId>>;
    /// Ask CAS `OPEN -> EXPIRED`; `false` when 0 rows match.
    async fn expire_ask(&self, tx: &mut Self::Txn, ask: AskId) -> BpResult<bool>;
    /// Ask CAS `OPEN -> ANSWERED`; `false` when 0 rows match.
    async fn answer_ask(&self, tx: &mut Self::Txn, ask: AskId) -> BpResult<bool>;
    /// Inserts an OPEN ask (kind `dup`) about `bp`, or about the confirm when no row holds it (W8).
    async fn insert_ask(&self, tx: &mut Self::Txn, bp: Option<BookingPostId>) -> BpResult<AskId>;

    /// Inserts `(bp, kind)` once (`ON CONFLICT DO NOTHING`); `true` if it was new.
    async fn raise_alert(
        &self,
        tx: &mut Self::Txn,
        bp: BookingPostId,
        kind: AlertKind,
        at: UtcTime,
    ) -> BpResult<bool>;
    /// Sets `retired_at` on every open alert of `bp`.
    async fn retire_alerts(
        &self,
        tx: &mut Self::Txn,
        bp: BookingPostId,
        at: UtcTime,
    ) -> BpResult<()>;
    /// Records the FR-88 group note of a hold.
    async fn insert_note(&self, tx: &mut Self::Txn, bp: BookingPostId, text: &str) -> BpResult<()>;

    /// `setting` `lks_jid_allowlist` (locked) and `fr60_bullion_jid`.
    async fn allowlist(&self, tx: &mut Self::Txn) -> BpResult<(Vec<String>, String)>;
    /// Writes a new `lks_jid_allowlist` version.
    async fn set_allowlist(&self, tx: &mut Self::Txn, jids: Vec<String>) -> BpResult<()>;

    /// The `ledger_head` step, last in every write txn.
    async fn ledger_head(&self, tx: &mut Self::Txn) -> BpResult<()>;

    /// `(tgname, tgenabled)` from `pg_trigger` for `names`.
    async fn triggers(&self, names: &[&'static str]) -> BpResult<Vec<(String, char)>>;
}
