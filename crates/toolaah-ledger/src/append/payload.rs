//! Canonical payload v1 and the event hash (layout in the `append` module doc).

use bumpalo::Bump;
use bumpalo::collections::Vec as BumpVec;
use toolaah_ports::{Error, ErrorCode, NewEvent};
use toolaah_types::EventSeq;

/// `prev_hash` of event 1 and `last_hash` of the genesis head (sql/0010 `ledger_head`).
pub const GENESIS_HASH: [u8; 32] = [0; 32];

/// Appends the canonical payload v1 of `event` at `seq` to `out`.
pub fn canonical_payload_v1(
    _seq: EventSeq,
    _reverses_seq: Option<EventSeq>,
    _event: &NewEvent,
    _out: &mut BumpVec<'_, u8>,
) -> Result<(), Error> {
    Err(Error::new(ErrorCode::Internal, "not implemented"))
}

/// `sha256(prev_hash || canonical_payload_v1(..))`, the payload built in `arena`.
pub fn event_hash_v1(
    _prev_hash: &[u8; 32],
    _seq: EventSeq,
    _reverses_seq: Option<EventSeq>,
    _event: &NewEvent,
    _arena: &Bump,
) -> Result<[u8; 32], Error> {
    Err(Error::new(ErrorCode::Internal, "not implemented"))
}
