//! Storage seam for `append_event`: lock the head, insert one event, move the head (sql/0010).

use std::future::Future;

use toolaah_ports::{Error, NewEvent};
use toolaah_types::EventSeq;

/// The `ledger_head` row `id = 1` (sql/0010 `ledger_head`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// `last_seq`; 0 at genesis.
    pub last_seq: EventSeq,
    /// `last_hash`; `GENESIS_HASH` at genesis.
    pub last_hash: [u8; 32],
}

/// One `event` row to insert (sql/0010 `event`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventRow<'a> {
    /// `seq`, `last_seq + 1`.
    pub seq: EventSeq,
    /// `prev_hash`, the head's `last_hash`.
    pub prev_hash: [u8; 32],
    /// `hash = sha256(prev_hash || canonical payload v1)`.
    pub hash: [u8; 32],
    /// `reverses_seq`; always `None` from `append_event`.
    pub reverses_seq: Option<EventSeq>,
    /// The caller's event, stored field for field.
    pub event: &'a NewEvent,
}

/// The three statements `append_event` issues. An implementation runs all of them in the
/// caller's transaction and never begins or commits one (04-lld/00-contracts-db-ledger §3).
pub trait AppendStore: Send {
    /// `SELECT last_seq, last_hash FROM ledger_head WHERE id = 1 FOR UPDATE`.
    fn lock_head(&mut self) -> impl Future<Output = Result<Head, Error>> + Send;
    /// One `INSERT INTO event`.
    fn insert_event(
        &mut self,
        row: &EventRow<'_>,
    ) -> impl Future<Output = Result<(), Error>> + Send;
    /// `UPDATE ledger_head SET last_seq, last_hash WHERE id = 1`.
    fn update_head(&mut self, head: &Head) -> impl Future<Output = Result<(), Error>> + Send;
}
