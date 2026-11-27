#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::arithmetic_side_effects)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]
//! U1.2 M02 append: hash-chained events under `ledger_head` (owned by U1.2).

mod payload;
mod store;

pub use payload::{GENESIS_HASH, canonical_payload_v1, event_hash_v1};
pub use store::{AppendStore, EventRow, Head};

use toolaah_ports::{Error, ErrorCode, NewEvent};
use toolaah_types::EventSeq;

/// Appends `event` through `store` in the caller's transaction and returns its `seq`.
pub async fn append_event<S: AppendStore + ?Sized>(
    _store: &mut S,
    _event: &NewEvent,
) -> Result<EventSeq, Error> {
    Err(Error::new(ErrorCode::Internal, "not implemented"))
}
