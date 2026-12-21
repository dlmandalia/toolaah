#![cfg(feature = "postgres")]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1, so result_large_err fires on every
// `Result<_, Error>` helper (ports README); it is allowed in this module only.
#![allow(clippy::result_large_err)]
//! U2.00d M12 Postgres stores and the `AllocService` adapter (03-hld-modules §2 M12;
//! 04-lld/00-contracts-db-ledger.md §3). Plain `sqlx` against the `contracts/sql` tables; every
//! query is a `&'static str` with bound parameters.
//!
//! # Stores
//! - [`PgCommitStore`]: `snapshot` reads the run's G13 candidate sell trades (on the run date),
//!   their live allocations as pins and the free bars of their one commodity, from the pool and
//!   outside any txn. `save` runs in the caller's txn through the `Tx` port only.
//! - [`PgPathBStore`]: `bars_by_no` and `open_sell_trades` read from the pool; `save_pinned` runs
//!   in the caller's txn through the `Tx` port and stamps `package_qty` from the bar's commodity.
//! - [`PgReallotStore`]: `snapshot` reads from the pool; `apply` runs in a READ COMMITTED sqlx txn
//!   of its own (`lock_timeout` 1 s), as no `Tx` crosses the `ReallotStore` seam.
//! - [`PgFutureGateStore`]: the G13 scan and the single sell-trade read, from the pool.
//!
//! Pinned bars are passed to M11 in `SolveInput::bars` as well as in `pins`: the solver keeps a
//! pin only when its bar is in `bars` (`toolaah-alloc-engine` `pins`).
//!
//! Both snapshots cap `SolveInput::bars` at the M11 bar limit (`cap::SOLVER_MAX_BARS`, CR-044):
//! the kept bars first (commit: every live allocation of the candidate trades; re-allot: the
//! trade's pinned, locked and `COMMITTED` bars), then free bars in ascending bar id up to the
//! limit. Left-out free bars are not offered and not in the re-allot read set; each capped snapshot
//! that is solved logs `allotment_bar_cap_hit=1` with the free-bar count, and an infeasible capped
//! solve returns the "narrow by lot" error (CR-106, ADR-031 §4). Kept bars alone over the limit
//! are all offered and M11 rejects them.
//!
//! # Lock order
//! `contracts/sql/lock_order.txt`: `trade -> receipt -> bar -> allocation -> ... -> ledger_head`,
//! same-table rows by id. `save` and `save_pinned` take `trade FOR SHARE` on each distinct trade in
//! ascending id before the first `INSERT INTO allocation`, then insert by ascending `bar_id`
//! (M5, 04-lld/10-delta-v053-txn.md §5). `apply` locks the trade `FOR UPDATE`, then its read-set
//! bars `FOR SHARE`, then the read-set and live allocations `FOR UPDATE`, each by id.
//!
//! # Live-bar clashes
//! Inserts use `ON CONFLICT (bar_id) WHERE state <> 'REVERSED' DO NOTHING RETURNING id`; no row
//! back is `BAR_ALLOCATED`. Through the `Tx` port a 23505 would surface as `INTERNAL`.
//!
//! # Re-allot state
//! There is no `reallot_state` column. It is derived read-only from the outbox: `PENDING` while a
//! `kind = 'reallot'` row in `NEW` or `CLAIMED` names the trade at a payload version at or above
//! `trade.version`, else `DONE`. `apply` bumps `trade.version`, so `DONE` and the new ETag
//! commit together. Rows are never deleted; a replaced allocation becomes `REVERSED`.

mod cap;
mod commit;
mod error;
mod future_gate;
mod path_b;
mod reallot;
mod row;
mod service;

pub use commit::PgCommitStore;
pub use future_gate::PgFutureGateStore;
pub use path_b::PgPathBStore;
pub use reallot::{PgReallotStore, reallot_state};
pub use service::PgAllocService;
