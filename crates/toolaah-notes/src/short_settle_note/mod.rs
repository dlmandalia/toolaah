//! U2.57 M38 short-settle note: the FR-127 CN/DN issued when a short is settled (FR-159), and the
//! `short_settle_sign` rule that picks CN or DN.
//!
//! Runs in the caller's (U2.56) settle transaction, 04-lld/10-delta-v053-txn.md §2: after the step 3
//! stamp UPDATE, the note goes through U2.26 NoteService (steps 4-5: series upsert + lock, note
//! ISSUED + note_number) only when the stamp hit 1 row and the rounded amount is not 0. The note has
//! no settlement row, so `settlement_id` is NULL (m8, CR-043); the only guard against a second note
//! is the stamp. The rule is written into the FR-127 `reason` (no note column holds it).
//!
//! The rule comes from the caller. Reading `short_settle_sign` from the app config and the
//! primary-vs-standby check are not in this unit. Opens, commits and rolls back nothing.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::cmp::Ordering;

use toolaah_ports::{Error, ErrorCode, FieldErr, NoteDirection, NoteKind, Side, Source, Tx};
use toolaah_types::{ExactMoney, Money, PartyId, Qty, TradeId, TypesError, value_at_rate};

use crate::note::{IssueRequest, Issued, NoteRecord, NoteStore, Notes};

/// Config field the rule is read from (FR-159).
const FIELD: &str = "short_settle_sign";

/// Who bears the price difference on a settled short (FR-159 `short_settle_sign`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShortSettleSign {
    /// `deliverer_pays`: the side that delivered short pays the difference.
    #[default]
    DelivererPays,
    /// `client_pays`: the client pays the difference.
    ClientPays,
}

impl ShortSettleSign {
    /// Strict parse: exactly `deliverer_pays` or `client_pays`; anything else is 1001 `VALIDATION`
    /// on `short_settle_sign`, never the default.
    pub fn parse(s: &str) -> Result<ShortSettleSign, Error> {
        match s {
            "deliverer_pays" => Ok(ShortSettleSign::DelivererPays),
            "client_pays" => Ok(ShortSettleSign::ClientPays),
            _ => Err(validation(FIELD, "must be deliverer_pays or client_pays")),
        }
    }

    /// The config string; `parse(as_str())` round-trips.
    pub const fn as_str(self) -> &'static str {
        match self {
            ShortSettleSign::DelivererPays => "deliverer_pays",
            ShortSettleSign::ClientPays => "client_pays",
        }
    }
}

/// CN or DN to the client for a short with diff sign `d`; `None` when `d` is 0.
///
/// For `d > 0`: `deliverer_pays` gives a BUY client a CN and a SELL client a DN; `client_pays` gives
/// a BUY client a DN and a SELL client a CN. `d < 0` flips CN and DN. A side other than BUY or
/// SELL is 1001 `VALIDATION` on `side`.
pub fn note_kind(
    rule: ShortSettleSign,
    side: Side,
    d: Ordering,
) -> Result<Option<NoteKind>, Error> {
    let positive =
        match (rule, side) {
            (ShortSettleSign::DelivererPays, Side::Buy)
            | (ShortSettleSign::ClientPays, Side::Sell) => NoteKind::Cn,
            (ShortSettleSign::DelivererPays, Side::Sell)
            | (ShortSettleSign::ClientPays, Side::Buy) => NoteKind::Dn,
            _ => return Err(validation("side", "must be buy or sell")),
        };
    Ok(match d {
        Ordering::Greater => Some(positive),
        Ordering::Less => Some(match positive {
            NoteKind::Cn => NoteKind::Dn,
            NoteKind::Dn => NoteKind::Cn,
        }),
        Ordering::Equal => None,
    })
}

/// FR-127 direction of a kind: CN = we pay, DN = the party pays.
pub const fn direction(kind: NoteKind) -> NoteDirection {
    match kind {
        NoteKind::Cn => NoteDirection::Payable,
        NoteKind::Dn => NoteDirection::Receivable,
    }
}

/// `d = (day_rate - booked_rate) x pending`, rates in paise per `basis`, |d| rounded half-up to
/// whole rupees, then signed (U2.25 rounding via `value_at_rate` + `round_rupee`). Overflow is
/// `Internal`, never a wrap.
pub fn short_amount(
    pending: Qty,
    day_rate: Money,
    booked_rate: Money,
    basis: Qty,
) -> Result<Money, Error> {
    let (_, exact) = exact_amount(pending, day_rate, booked_rate, basis)?;
    exact.round_rupee().map_err(calc_err)
}

/// `day_rate - booked_rate` and the exact `d`, sub-paise kept.
fn exact_amount(
    pending: Qty,
    day_rate: Money,
    booked_rate: Money,
    basis: Qty,
) -> Result<(Money, ExactMoney), Error> {
    let diff = day_rate.checked_sub(booked_rate).map_err(calc_err)?;
    let exact = value_at_rate(pending, diff, basis).map_err(calc_err)?;
    Ok((diff, exact))
}

/// One short settle, as U2.56 holds it after the stamp (FR-159, FR-127).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortSettle {
    /// The step 3 stamp result (CR-034 closed-short stamp): `true` on 1 row.
    pub stamped: bool,
    /// The same `pending` passed to the stamp; it is the note qty (1e-4 units).
    pub pending: Qty,
    /// The `short_settle_sign` in force.
    pub sign_rule: ShortSettleSign,
    /// The client's (trade's) side as booked.
    pub side: Side,
    /// Day rate: FR-127 sq-off MCX, paise per `rate_basis`.
    pub day_rate: Money,
    /// Booked rate: FR-127 booked MCX, paise per `rate_basis`.
    pub booked_rate: Money,
    /// The trade's `rate_basis` (FR-77), 1e-4 units.
    pub rate_basis: Qty,
    /// The settled trade; its invoice issuer picks the series (D-631).
    pub trade: TradeId,
    /// FR-127 party.
    pub party: PartyId,
    /// FR-127 booking serial (sql/0003 `trade.serial`).
    pub booking_serial: i32,
    /// FR-127 source (`wa|ui`).
    pub source: Source,
}

/// What [`issue`] did; `sign_rule` is the rule used, for the settle event `after.sign_rule`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShortSettleOutcome {
    /// The stamp hit 0 rows: no note, no series lock.
    NotStamped,
    /// `d` rounds to Rs 0: no note, no series lock, no number. The caller logs it.
    ZeroDiff {
        /// The rule used.
        sign_rule: ShortSettleSign,
    },
    /// A note was issued.
    Issued {
        /// CN or DN to the client.
        kind: NoteKind,
        /// |d| rounded to whole rupees, in paise.
        amount: Money,
        /// The rule used; the same value is in the note's `reason`.
        sign_rule: ShortSettleSign,
        /// The note row from NoteService, with its id and note number.
        note: Box<NoteRecord>,
    },
}

/// Issues the FR-127 note for one short settle inside the caller's `tx` (txn §2 steps 4-5, m8).
pub async fn issue<S: NoteStore>(
    notes: &Notes<S>,
    tx: &mut Box<dyn Tx>,
    s: &ShortSettle,
) -> Result<ShortSettleOutcome, Error> {
    if !s.stamped {
        return Ok(ShortSettleOutcome::NotStamped);
    }
    let (diff, exact) = exact_amount(s.pending, s.day_rate, s.booked_rate, s.rate_basis)?;
    let rounded = exact.round_rupee().map_err(calc_err)?;
    let Some(kind) = note_kind(s.sign_rule, s.side, rounded.paise().cmp(&0))? else {
        return Ok(ShortSettleOutcome::ZeroDiff {
            sign_rule: s.sign_rule,
        });
    };
    let amount = rounded
        .paise()
        .checked_abs()
        .map(Money::from_paise)
        .ok_or_else(|| calc_err(TypesError::Overflow))?;
    // NoteService takes whole paise and picks the kind from the sign (> 0 DN, < 0 CN). Truncating
    // the exact amount toward zero keeps the rounding: the 50-paise threshold is a whole paise.
    let magnitude = exact
        .numer()
        .checked_div(exact.denom())
        .and_then(|p| i64::try_from(p).ok())
        .and_then(i64::checked_abs)
        .ok_or_else(|| calc_err(TypesError::Overflow))?;
    let signed = match kind {
        NoteKind::Dn => magnitude,
        NoteKind::Cn => -magnitude,
    };
    let req = IssueRequest {
        settlement_id: None,
        trade: s.trade,
        party: s.party,
        booking_serial: s.booking_serial,
        reason: Some(format!(
            "FR-159 short settle; sign_rule={}",
            s.sign_rule.as_str()
        )),
        qty: s.pending,
        booked_mcx: s.booked_rate,
        sqoff_mcx: s.day_rate,
        diff_per_kg: diff,
        amount: Money::from_paise(signed),
        source: s.source,
    };
    match notes.issue(tx, &req).await? {
        Issued::Note(note) => Ok(ShortSettleOutcome::Issued {
            kind,
            amount,
            sign_rule: s.sign_rule,
            note,
        }),
        Issued::NoNote => Err(Error::new(
            ErrorCode::Internal,
            "NoteService issued no note for a non-zero short settle",
        )),
    }
}

fn validation(path: &'static str, rule: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, rule);
    e.fields.push(FieldErr::new(path, rule));
    e
}

fn calc_err(e: TypesError) -> Error {
    Error::new(ErrorCode::Internal, format!("short settle amount: {e}"))
}
