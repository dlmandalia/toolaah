//! M09 client confirm trigger (U2.43): a confirmation is due only for a complete client trade with
//! both MCX and premium booked (04-lld/07-delta-v038-confirm.md §1; 06-delta-v032-data.md §2 B1;
//! FR-73). Field check on the already-read trade: no lock, no query, no port call beyond the sink.
//! A skip writes nothing and warns nothing. Dedupe on the trade id lives in the notify enqueue.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (Cow + SmallVec<[FieldErr; 4]>, >= 256 bytes),
// so result_large_err fires on every function here; it is allowed in this module only.
#![allow(clippy::result_large_err)]

use toolaah_ports::{Error, PartyRole, Trade};
use toolaah_types::TradeId;

/// Why no confirmation is due (07-delta-v038-confirm §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// Supplier or purchase trade: no confirmation in v1 (B1).
    NotClient,
    /// The trade is not complete yet (FR-73).
    Incomplete,
    /// The MCX reference rate is not booked (FR-141).
    McxMissing,
    /// The premium is not booked (FR-141).
    PremiumMissing,
}

/// Whether a client confirmation is due for the trade (07-delta-v038-confirm §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmDecision {
    /// Client, complete, MCX and premium booked: request the confirmation.
    Due,
    /// No confirmation; nothing is written.
    Skipped(SkipReason),
}

/// Receives the request to enqueue the client confirmation for a trade (U2.43; wired by a later CR).
pub trait ConfirmSink {
    /// Requests the confirmation for `trade_id`.
    fn request(&mut self, trade_id: TradeId) -> Result<(), Error>;
}

/// Decides from the already-read trade, the counterparty role and the caller's completion flag.
pub fn decide(trade: &Trade, role: PartyRole, complete: bool) -> ConfirmDecision {
    let skip = if role != PartyRole::Client {
        SkipReason::NotClient
    } else if !complete {
        SkipReason::Incomplete
    } else if trade.mcx_paise.is_none() {
        SkipReason::McxMissing
    } else if trade.premium_paise.is_none() {
        SkipReason::PremiumMissing
    } else {
        return ConfirmDecision::Due;
    };
    ConfirmDecision::Skipped(skip)
}

/// Calls `sink.request(trade.id)` exactly once when due, and never on a skip.
pub fn on_trade<S: ConfirmSink>(
    trade: &Trade,
    role: PartyRole,
    complete: bool,
    sink: &mut S,
) -> Result<ConfirmDecision, Error> {
    let decision = decide(trade, role, complete);
    if decision == ConfirmDecision::Due {
        sink.request(trade.id)?;
    }
    Ok(decision)
}
