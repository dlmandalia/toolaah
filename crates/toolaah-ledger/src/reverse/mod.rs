#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]
// The port fixes `Error` (04-lld/00-error-codes §1, >= 256 bytes), as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! U1.3 M02 `reverse` and `verify_chain` (FR-67; 03-hld-modules §2 M02; sql/0010).
//!
//! - [`reverse`] undoes an event by appending one new event whose
//!   `reverses_seq` names the target. The target row is never updated or
//!   deleted; [`ReverseStore`] has no operation that could do so.
//! - [`verify_chain`] walks the `event` hash chain from genesis (seq 0,
//!   32 zero bytes) in bounded batches, checks seq, `prev_hash` and the
//!   recomputed `hash` of every row, then checks the end against
//!   `ledger_head`. It returns the last seq checked; any break is `INTERNAL`.
//!
//! Both are injected with their storage ([`ReverseStore`]) and the event hash
//! rule (a `Fn(&Hash32, &EventRow) -> Result<Hash32, Error>` over the previous
//! hash and every column except `hash`). The rule is fallible because
//! `event_hash_v1` is (an unknown `Source` or `ParseMethod` is `INTERNAL`); its
//! error is returned at once and no later store call is made. This module
//! defines no payload encoding.
//!
//! The production wiring is `pg::PgLedger` (feature `postgres`), the single
//! `impl Ledger`: its store checks the target with `SELECT seq FROM event WHERE
//! seq = $1` in the caller's `Tx` (so an event appended earlier in the same txn
//! is found), takes the head with the 5-round-trip lock (`last_seq FOR UPDATE`,
//! then `last_hash` in four 8-byte `bigint` chunks, because the `Tx` port reads
//! only `bigint`), and hashes with `event_hash_v1(prev, seq, Some(reverses),
//! event)` in an arena allocated before the lock. `verify_chain` reads `event`
//! and `ledger_head` on the `PgDb` reads pool with no lock. `PgLedger` puts
//! `before`, `after` and `unit_snapshot` into Postgres's `jsonb::text` form
//! before calling [`reverse`], so the hashed text is the stored text.
//!
//! Head-lock ordering (04-lld/00-contracts-db-ledger §3): `ledger_head` is
//! locked last in the caller's txn. `reverse` checks the target first, then
//! reads the head with `Some(tx)` (the store takes `ledger_head FOR UPDATE`
//! there), then hashes, inserts the event and updates the head. Nothing else
//! runs between the head read and the head update (head-lock rule: no I/O or
//! CPU over 10 ms under `ledger_head`). On any error no later store call is
//! made; the caller's txn rolls back a written event.

use std::future::Future;

use toolaah_ports::{Error, ErrorCode, NewEvent, Tx};
use toolaah_types::EventSeq;

/// A 32-byte sha256 value (`event.hash`, `event.prev_hash`, `ledger_head.last_hash`).
pub type Hash32 = [u8; 32];

/// `ledger_head.last_hash` at genesis, when `last_seq` is 0 (sql/0010).
pub const GENESIS_HASH: Hash32 = [0; 32];

/// Rows per `events_after` read in [`verify_chain`]; the table is never loaded whole.
pub const VERIFY_BATCH: usize = 1000;

/// An `event` row without its `hash`: everything the hash rule covers (sql/0010).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventRow {
    /// `seq`.
    pub seq: EventSeq,
    /// `prev_hash`: the hash of the event at `seq - 1`, or [`GENESIS_HASH`].
    pub prev_hash: Hash32,
    /// The caller's columns (`at` .. `asset_sha256`).
    pub event: NewEvent,
    /// `reverses_seq`.
    pub reverses_seq: Option<EventSeq>,
}

/// A stored `event` row: the hashed columns and `hash` (sql/0010).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredEvent {
    /// Every column except `hash`.
    pub row: EventRow,
    /// `hash` = hash rule(`prev_hash`, `row`).
    pub hash: Hash32,
}

/// The `ledger_head` row: `last_seq`, `last_hash` (sql/0010).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// `last_seq`.
    pub seq: EventSeq,
    /// `last_hash`.
    pub hash: Hash32,
}

/// Storage for [`reverse`] and [`verify_chain`]. Event rows can only be read
/// and inserted. `reverse` reads in the caller's txn ([`ReverseStore::head`]
/// with `Some(tx)` locks `ledger_head FOR UPDATE`); `verify_chain` reads with
/// `None`, outside any txn. Writes always run in the caller's txn.
pub trait ReverseStore: Send + Sync {
    /// Whether an event at `seq` exists, read in the caller's txn.
    fn event_exists(
        &self,
        tx: &mut Box<dyn Tx>,
        seq: EventSeq,
    ) -> impl Future<Output = Result<bool, Error>> + Send;

    /// The `ledger_head` row; locked `FOR UPDATE` when `tx` is `Some`.
    fn head(
        &self,
        tx: Option<&mut Box<dyn Tx>>,
    ) -> impl Future<Output = Result<Head, Error>> + Send;

    /// Inserts one `event` row.
    fn insert_event(
        &self,
        tx: &mut Box<dyn Tx>,
        event: &StoredEvent,
    ) -> impl Future<Output = Result<(), Error>> + Send;

    /// Sets `ledger_head` to `head`.
    fn update_head(
        &self,
        tx: &mut Box<dyn Tx>,
        head: Head,
    ) -> impl Future<Output = Result<(), Error>> + Send;

    /// Up to `limit` events with seq greater than `after`, in ascending seq.
    fn events_after(
        &self,
        after: EventSeq,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<StoredEvent>, Error>> + Send;
}

/// `Ledger::reverse`: appends `event` as the reversal of event `reverses` in
/// the caller's txn and returns its seq. A missing target (seq 0 included)
/// is `NOT_FOUND` with no writes; store and hash-rule errors are returned as
/// they are.
pub async fn reverse<S, H>(
    store: &S,
    hash: H,
    tx: &mut Box<dyn Tx>,
    reverses: EventSeq,
    event: NewEvent,
) -> Result<EventSeq, Error>
where
    S: ReverseStore,
    H: Fn(&Hash32, &EventRow) -> Result<Hash32, Error>,
{
    if !store.event_exists(tx, reverses).await? {
        return Err(Error::new(
            ErrorCode::NotFound,
            format!("reverse: no event at seq {}", reverses.get()),
        ));
    }
    let head = store.head(Some(&mut *tx)).await?;
    let Some(seq) = head.seq.get().checked_add(1) else {
        return Err(Error::new(
            ErrorCode::Internal,
            "reverse: event seq overflow",
        ));
    };
    let row = EventRow {
        seq: EventSeq::new(seq),
        prev_hash: head.hash,
        event,
        reverses_seq: Some(reverses),
    };
    let new = StoredEvent {
        hash: hash(&head.hash, &row)?,
        row,
    };
    store.insert_event(tx, &new).await?;
    store
        .update_head(
            tx,
            Head {
                seq: new.row.seq,
                hash: new.hash,
            },
        )
        .await?;
    Ok(new.row.seq)
}

/// `Ledger::verify_chain` with [`VERIFY_BATCH`] rows per read.
pub async fn verify_chain<S, H>(store: &S, hash: H) -> Result<EventSeq, Error>
where
    S: ReverseStore,
    H: Fn(&Hash32, &EventRow) -> Result<Hash32, Error>,
{
    verify_chain_batched(store, hash, VERIFY_BATCH).await
}

/// [`verify_chain`] with `batch` rows per read (0 is read as 1). Makes no writes.
pub async fn verify_chain_batched<S, H>(store: &S, hash: H, batch: usize) -> Result<EventSeq, Error>
where
    S: ReverseStore,
    H: Fn(&Hash32, &EventRow) -> Result<Hash32, Error>,
{
    let batch = batch.max(1);
    let mut last = Head {
        seq: EventSeq::new(0),
        hash: GENESIS_HASH,
    };
    loop {
        let events = store.events_after(last.seq, batch).await?;
        let full = events.len() >= batch;
        for ev in events {
            let seq = ev.row.seq.get();
            if Some(seq) != last.seq.get().checked_add(1) {
                return Err(chain_break(
                    seq,
                    &format!("seq gap after seq {}", last.seq.get()),
                ));
            }
            if ev.row.prev_hash != last.hash {
                return Err(chain_break(seq, "prev_hash mismatch"));
            }
            if ev.hash != hash(&last.hash, &ev.row)? {
                return Err(chain_break(seq, "hash mismatch"));
            }
            last = Head {
                seq: ev.row.seq,
                hash: ev.hash,
            };
        }
        if !full {
            break;
        }
    }
    let head = store.head(None).await?;
    if head != last {
        return Err(Error::new(
            ErrorCode::Internal,
            format!(
                "verify_chain: head mismatch: head at seq {}, chain ends at seq {} ({})",
                head.seq.get(),
                last.seq.get(),
                if head.hash == last.hash {
                    "same hash"
                } else {
                    "hash differs"
                }
            ),
        ));
    }
    Ok(last.seq)
}

fn chain_break(seq: i64, kind: &str) -> Error {
    Error::new(
        ErrorCode::Internal,
        format!("verify_chain: break at seq {seq}: {kind}"),
    )
}
