#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects
)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]
//! U1.2 M02 append: hash-chained events under `ledger_head` (03-hld-modules §2 M02; sql/0010).
//!
//! # Append sequence
//! `append_event` runs inside the caller's write transaction and never begins or commits one
//! (04-lld/00-contracts-db-ledger §3):
//! 1. `lock_head`: `SELECT last_seq, last_hash FROM ledger_head WHERE id = 1 FOR UPDATE`. The
//!    head is the last lock of the save txn (`contracts/sql/lock_order.txt`).
//! 2. `seq = last_seq + 1` (`INTERNAL` on overflow), `prev_hash = last_hash`,
//!    `hash = event_hash_v1(prev_hash, seq, None, event)`.
//! 3. `insert_event`: one `INSERT INTO event` with `reverses_seq = NULL`.
//! 4. `update_head`: `ledger_head = (seq, hash)`.
//!
//! Head-lock rule (§3): while the head is held, only the payload encoding (into an arena), the
//! SHA-256 and the insert run; no other I/O, logging or allocation beyond the arena, which is
//! reserved before `lock_head`. Any `Err` returns at
//! once with no further store call, so the caller's rollback leaves no trace. Store errors pass
//! through unchanged.
//!
//! # Postgres store
//! `pg::PgLedger` (feature `postgres`) runs `append_event` over an `AppendStore` on the caller's
//! `Tx`. `lock_head` takes 5 round trips: `SELECT last_seq .. FOR UPDATE`, then `last_hash` in
//! four 8-byte chunks, because the `Tx` port reads only `bigint`. `insert_event` and
//! `update_head` are one statement each, in the same `Tx`. Before `append_event` runs, and so
//! before the head lock, `PgLedger` replaces `before`, `after` and `unit_snapshot` with
//! Postgres's `jsonb::text` form of each (one query on the `PgDb` reads pool), so the text hashed
//! below is the text `jsonb` stores and reads back. Its other reads (`verify_chain`) use the
//! reads pool too.
//!
//! # Canonical payload v1
//! `hash = sha256(prev_hash || payload)`. The payload is these fields in this order, with no
//! separators:
//! 1. ASCII tag `toolaah.event.v1` (16 bytes, no length prefix)
//! 2. `seq`: i64 BE
//! 3. `reverses_seq`: opt(i64 BE)
//! 4. `at.unix_micros()`: i64 BE
//! 5. `actor`: str
//! 6. `source`: str, `"wa"`, `"ui"` or `"system"`
//! 7. `action`: str
//! 8. `object_type`: str
//! 9. `object_id`: str
//! 10. `before`: opt(str)
//! 11. `after`: opt(str)
//! 12. `version.get()`: i32 BE
//! 13. `msg_id`: opt(str)
//! 14. `parse`: opt(`method` str (`"code"` or `"ai"`), then `provider`, `model`, `prompt_ver`,
//!     `schema_ver`, `rules_ver` each opt(str), then `latency_ms` u32 BE)
//! 15. `unit_snapshot`: opt(str)
//! 16. `asset_sha256`: opt(32 raw bytes)
//!
//! **str** is the UTF-8 byte length as u64 BE, then the bytes. **opt(x)** is `0x00` when absent,
//! or `0x01` then x. JSON text is hashed exactly as given, with no normalisation. An unknown
//! future `Source` or `ParseMethod` variant is `INTERNAL`.
//!
//! This layout is permanent once events are stored. Any change needs a new tag (`v2`) and a CR.

mod payload;
mod store;

pub use payload::{GENESIS_HASH, canonical_payload_v1, event_hash_v1};
pub use store::{AppendStore, EventRow, Head};

use bumpalo::Bump;
use toolaah_ports::{Error, ErrorCode, NewEvent};
use toolaah_types::EventSeq;

/// Arena bytes reserved per append (payload buffer plus bump overhead).
pub(crate) const ARENA_CAPACITY: usize = 1024;

/// Appends `event` through `store` in the caller's transaction and returns its `seq`.
pub async fn append_event<S: AppendStore + ?Sized>(
    store: &mut S,
    event: &NewEvent,
) -> Result<EventSeq, Error> {
    // Allocated before the head lock; a typical payload fits without a new chunk.
    let arena = Bump::with_capacity(ARENA_CAPACITY);
    let head = store.lock_head().await?;
    let seq = head
        .last_seq
        .get()
        .checked_add(1)
        .map(EventSeq::new)
        .ok_or_else(|| Error::new(ErrorCode::Internal, "event seq overflow"))?;
    let prev_hash = head.last_hash;
    let hash = event_hash_v1(&prev_hash, seq, None, event, &arena)?;
    let row = EventRow {
        seq,
        prev_hash,
        hash,
        reverses_seq: None,
        event,
    };
    store.insert_event(&row).await?;
    store
        .update_head(&Head {
            last_seq: seq,
            last_hash: hash,
        })
        .await?;
    Ok(seq)
}
