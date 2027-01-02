//! M01 toolaah-db: pool classes, `Db::tx()`, quorum probe and lock order (03-hld-modules §2 M01).
//!
//! - **Pool classes** (04-lld/01-budgets-core M01; 04-lld/00-contracts-db-ledger.md §3): one sqlx
//!   pool budget of 16 on the primary, split into writes 8, reads 6 and outbox 2, each with its own
//!   acquire timeout (writes 1 s; the claim path passes <= 250 ms) and a statement cache of 64 per
//!   connection. An acquire timeout is `BUSY` with nothing held or written.
//! - **Txn sequence** (04-lld/00-contracts-db-ledger.md §3): deadline check (`DEADLINE`), quorum
//!   pre-check before any connection or BEGIN (`QUORUM_LOST`), acquire from writes,
//!   `BEGIN ISOLATION LEVEL READ COMMITTED`, `lock_timeout` = remaining deadline. Dropping a `PgTx`
//!   without commit rolls back; a statement error means the txn never commits.
//! - **Never cancel COMMIT** (04-lld/00-contracts-db-ledger.md §3, F3): COMMIT runs in a detached
//!   task that owns the connection and is never aborted; no cancel, terminate or statement timeout.
//!   The caller waits until the txn deadline on the `Clock` port; past it the outcome is UNKNOWN
//!   and the reply is `HELD`, and a late COMMIT return is never reported as success.
//! - **Mon connection** (CR-215): `MonConn` is the dedicated non-pool `toolaah_mon` connection. A
//!   connection-level error drops it and the next call reopens it, with a backoff on the `Clock`
//!   port of 200 ms doubling to a 2 s cap; a call inside the backoff window opens no socket.
//! - **Lock order** (04-lld/00-contracts-db-ledger.md §3): `LOCK_ORDER` mirrors
//!   `contracts/sql/lock_order.txt`; `check_lock_order` validates a planned lock sequence.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in the ports crate.
#![allow(clippy::result_large_err)]

mod error;
mod lock_order;
mod mon;
mod pool;
mod quorum;
mod tx;

pub use lock_order::{LOCK_ORDER, check_lock_order};
pub use mon::{MonConn, RECONNECT_CAP, RECONNECT_FIRST, RECONNECTING};
pub use pool::{ClassConfig, DbConfig, PgDb};
pub use quorum::QuorumCache;
pub use tx::{PgTx, TxOpts};
