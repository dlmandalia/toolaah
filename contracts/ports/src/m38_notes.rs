//! M38 ports: CN/DN notes and qty-cut settle (03-hld-modules §2, ADR-020).
//!
//! `Calc` is pure and sync; `NoteService` and `SettleService` are service ports (04-lld/05-delta-v027-notes §1, §2).
//! Integer money only: `Money` paise, `Qty` 1e-4, whole rupees as `i64` (ADR-020 §7). M38 does not call M08 (B6, FR-129).
// The `Error` shape is fixed by 04-lld/00-error-codes §1, so result_large_err fires on the mockall
// expectations; it is allowed here only, as in `service.rs`.
#![allow(clippy::result_large_err)]

use async_trait::async_trait;
use toolaah_clock::{IstDate, UtcTime};
use toolaah_types::{AskId, IssuerId, Money, PartyId, Qty, TradeId, Version};

use crate::dto::{AskRef, Source, WriteCtx};
use crate::error::Error;

/// Id of a `note` row (sql/0200 `note`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NoteId(i64);

impl NoteId {
    /// Wraps a raw `bigint` id (sql/0200 `note.id`).
    pub const fn new(id: i64) -> NoteId {
        NoteId(id)
    }

    /// Returns the raw `bigint` id (sql/0200 `note.id`).
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Id of a `settlement` row (sql/0200 `settlement`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SettlementId(i64);

impl SettlementId {
    /// Wraps a raw `bigint` id (sql/0200 `settlement.id`).
    pub const fn new(id: i64) -> SettlementId {
        SettlementId(id)
    }

    /// Returns the raw `bigint` id (sql/0200 `settlement.id`).
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Note type, fixed at issue: diff > 0 is DN (party pays), diff < 0 is CN (we pay) (sql/0200 `note.kind`; ADR-020 §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteKind {
    /// `CN`: credit note, we pay.
    Cn,
    /// `DN`: debit note, the party pays.
    Dn,
}

/// Note status; DRAFT is dropped (sql/0200 `note.status`; D-630).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteStatus {
    /// `ISSUED`: every issue path inserts this.
    Issued,
    /// `SUPERSEDED`: replaced by a `-Rn` edit or a cancel; read-only.
    Superseded,
    /// `CANCELLED`: the reversal row of a cancel; takes no note number.
    Cancelled,
}

/// Who owes whom (sql/0200 `note.direction`; FR-127).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteDirection {
    /// `RECEIVABLE`: the party pays us.
    Receivable,
    /// `PAYABLE`: we pay the party.
    Payable,
}

/// A CN/DN note: the 14 FR-127 fields plus issuer, FY, settlement, version and links (sql/0200 `note`; notes §3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// `id`.
    pub id: NoteId,
    /// `issuer_id`: the issuer of the settled booking, else Settings `default_issuer` (notes §4, D-631).
    pub issuer: IssuerId,
    /// `fy`, in the existing `series.fy` form.
    pub fy: String,
    /// `settlement_id`; nullable: a short-settle note has no settlement row (10-delta-v053-txn m8,
    /// CR-043).
    pub settlement_id: Option<SettlementId>,
    /// `version`; sent as ETag, If-Match on edit and cancel.
    pub version: Version,
    /// `supersedes_note_id`: the note this row replaces.
    pub supersedes: Option<NoteId>,
    /// `reverses_note_id`: the note a CANCELLED row reverses.
    pub reverses: Option<NoteId>,
    /// FR-127 date: `note_date`.
    pub note_date: IstDate,
    /// FR-127 type: `kind`.
    pub kind: NoteKind,
    /// FR-127 party: `party_id`.
    pub party: PartyId,
    /// FR-127 booking serial: `booking_serial` (sql/0003 `trade.serial`).
    pub booking_serial: i32,
    /// FR-127 reason: `reason`.
    pub reason: Option<String>,
    /// FR-127 qty: `qty`, 1e-4 base unit.
    pub qty: Qty,
    /// FR-127 booked MCX: `booked_mcx_paise`.
    pub booked_mcx: Money,
    /// FR-127 sq-off MCX: `sqoff_mcx_paise`.
    pub sqoff_mcx: Money,
    /// FR-127 diff/kg: `diff_paise_per_kg`.
    pub diff_per_kg: Money,
    /// FR-127 amount: `amount_rupee`, plain signed whole rupees.
    pub amount_rupee: i64,
    /// FR-127 direction: `direction`.
    pub direction: NoteDirection,
    /// FR-127 source: `source` (`wa|ui`).
    pub source: Source,
    /// FR-127 note no.: `note_number` display (`n` or `n-Rk`); `None` on a CANCELLED row.
    pub note_number: Option<String>,
    /// FR-127 status: `status`.
    pub status: NoteStatus,
}

/// An immutable qty-cut settlement (sql/0200 `settlement`; notes §5, G9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settlement {
    /// `id`.
    pub id: SettlementId,
    /// `trade_id`.
    pub trade_id: TradeId,
    /// `ask_id`: the `settle_prem` ask; one settlement per ask.
    pub ask_id: AskId,
    /// `cut_msg_id`: WA message id of the cut; `None` for a UI cut.
    pub cut_msg_id: Option<String>,
    /// `qty`, 1e-4 base unit.
    pub qty: Qty,
    /// `sell_net_paise`.
    pub sell_net: Money,
    /// `buyback_net_paise`.
    pub buyback_net: Money,
    /// `diff_paise_per_kg`.
    pub diff_per_kg: Money,
    /// `sqoff_mcx_paise`.
    pub sqoff_mcx: Money,
    /// `amount_rupee`, plain signed whole rupees.
    pub amount_rupee: i64,
    /// `trade_version` the cut was confirmed against (F6).
    pub trade_version: Version,
    /// `settle_dup_key`.
    pub settle_dup_key: Vec<u8>,
    /// `dup_ord`; a "distinct" answer adds one (T5).
    pub dup_ord: i16,
    /// `today_ist` from the Clock (R2-4).
    pub today_ist: IstDate,
    /// `at`.
    pub at: UtcTime,
}

/// `GET /v1/notes` query `type`, `issuer`, `fy`; `None` matches all (notes §2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteFilter {
    /// `type`.
    pub kind: Option<NoteKind>,
    /// `issuer`.
    pub issuer: Option<IssuerId>,
    /// `fy`.
    pub fy: Option<String>,
}

/// `POST /v1/trades/{id}/qty-cut` body `{qty, sqoff_mcx_paise}` (notes §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QtyCut {
    /// `qty` to cut, 1e-4 base unit.
    pub qty: Qty,
    /// `sqoff_mcx_paise`.
    pub sqoff_mcx_paise: Money,
}

/// Settle calc input; each net is MCX + premium from M07 (notes §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalcInput {
    /// Cut qty, 1e-4 base unit.
    pub qty: Qty,
    /// Sell net rate, paise per kg.
    pub sell_net: Money,
    /// Buy-back net rate, paise per kg.
    pub buyback_net: Money,
}

/// Settle calc result (notes §3; ADR-020 §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalcOut {
    /// `sell_net - buyback_net`, paise per kg.
    pub diff_per_kg: Money,
    /// `qty x diff`, |amount| rounded half-up to whole rupees, then signed.
    pub amount_rupee: i64,
    /// `Dn` if diff > 0, `Cn` if diff < 0; `None` when diff = 0 (settlement row, no note).
    pub kind: Option<NoteKind>,
}

/// M38 calc failure (notes §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalcErr {
    /// Checked i64/i128 math overflowed.
    Overflow,
}

/// M38 pure port: the settle amount in a sync scope, i128 intermediates (notes §1, §3; ADR-020 §7).
#[cfg_attr(feature = "mock", mockall::automock)]
pub trait Calc: Send + Sync {
    /// Diff per kg, signed whole-rupee amount and note type for one cut (notes §3).
    fn settle(&self, input: &CalcInput) -> Result<CalcOut, CalcErr>;
}

/// CN/DN issue, `-Rn` edit, and cancel-burn.
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait NoteService: Send + Sync {
    /// `GET /v1/notes/{id}` (notes §2).
    async fn get(&self, id: NoteId) -> Result<Note, Error>;
    /// `GET /v1/notes?type&issuer&fy` (notes §2).
    async fn list(&self, filter: NoteFilter) -> Result<Vec<Note>, Error>;
    /// `PATCH /v1/notes/{id}` with If-Match: vN SUPERSEDED, new ISSUED `-Rn` (notes §2, §3 G11-R).
    async fn edit(
        &self,
        ctx: &WriteCtx,
        id: NoteId,
        expected: Version,
        reason: Option<String>,
    ) -> Result<Note, Error>;
    /// `POST /v1/notes/{id}/cancel` with If-Match: CANCELLED reversal, burns `n` (notes §2, §3 G11-C).
    async fn cancel(&self, ctx: &WriteCtx, id: NoteId, expected: Version) -> Result<Note, Error>;
}

/// Quantity-cut settle.
#[cfg_attr(feature = "mock", mockall::automock)]
#[async_trait]
pub trait SettleService: Send + Sync {
    /// `POST /v1/trades/{id}/qty-cut`, If-Match optional: opens the `settle_prem` ask only (notes §2; FR-5).
    async fn qty_cut(
        &self,
        ctx: &WriteCtx,
        trade: TradeId,
        expected: Option<Version>,
        cut: QtyCut,
    ) -> Result<AskRef, Error>;
    /// Confirms a `settle_prem` ask with its answer as JSON text; the note is `None` when diff = 0 (notes §2; ADR-020 §5).
    async fn confirm(
        &self,
        ctx: &WriteCtx,
        ask: AskId,
        answer: String,
    ) -> Result<(Settlement, Option<Note>), Error>;
    /// `GET /v1/settlements/{id}` (notes §2).
    async fn settlement_get(&self, id: SettlementId) -> Result<Settlement, Error>;
    /// `GET /v1/settlements` (notes §2).
    async fn settlement_list(&self) -> Result<Vec<Settlement>, Error>;
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn assert_copy<T: Copy>() {}

    #[test]
    fn m38_port_amended_in_place() {
        // Object safety: every M38 port is usable as `Arc<dyn _>`.
        let _: Option<Arc<dyn NoteService>> = None;
        let _: Option<Arc<dyn SettleService>> = None;
        let _: Option<Arc<dyn Calc>> = None;

        assert_copy::<CalcErr>();
        assert_eq!(CalcErr::Overflow, CalcErr::Overflow);

        // Exactly three statuses; DRAFT is dropped (D-630).
        let all = [
            NoteStatus::Issued,
            NoteStatus::Superseded,
            NoteStatus::Cancelled,
        ];
        for s in all {
            match s {
                NoteStatus::Issued | NoteStatus::Superseded | NoteStatus::Cancelled => {}
            }
        }
        assert_eq!(all.len(), 3);

        // Integer money only and no M08 coupling (04-lld/05-delta-v027-notes §1).
        let src = include_str!("m38_notes.rs");
        for banned in [
            concat!("f", "32"),
            concat!("f", "64"),
            concat!("toolaah", "_tax"),
        ] {
            assert!(!src.contains(banned), "m38_notes.rs contains {banned}");
        }
    }
}
