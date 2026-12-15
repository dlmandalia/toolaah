#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1, so result_large_err fires on every
// `Result<_, Error>` helper (ports README); it is allowed in this module only.
#![allow(clippy::result_large_err)]
//! U1.23 M12 allocation commit, `AllocService::commit` (03-hld-modules §2 M12): one winner per
//! bar (NFR-16, NFR-24), one code path for every commodity (FR-85).
//!
//! # Flow
//! `Committer::commit` checks `peti`, reads a [`RunSnapshot`] through [`CommitStore::snapshot`],
//! has M11 [`AllocEngine::solve`](toolaah_ports::AllocEngine::solve) it and checks the plan, all
//! before BEGIN: no txn is open while the solver runs. Only then does it open one txn, insert the
//! new allocation rows, post one M13 excess entry per row, append one M02 ledger event and commit.
//! Any error drops the txn without commit, so an `Err` writes nothing.
//!
//! FR-124 (CR-161): a run with no due candidate trade whose party has an open sale due after the
//! run date ([`RunSnapshot::not_due_until`]) is `VALIDATION` on `date`, `sale is not due until
//! YYYY-MM-DD (FR-124)`, right after the snapshot and before the solve and BEGIN. A party with no open sale at
//! all still gets an empty plan.
//!
//! Before BEGIN, `package_qty_stamp_hook.rs` also stamps each new row's
//! [`NewAllocation::package_qty`] from [`BarMeta::commodity_package_qty`], the commodity row as
//! the snapshot read it (CR-036). A later commodity change does not touch a committed stamp.
//!
//! # Store seam
//! [`CommitStore`] is the storage this step needs: `snapshot` (a read outside the txn) and `save`
//! (insert in the caller's txn). It surfaces a 23505 on `allocation_bar_live_uq` as
//! `BAR_ALLOCATED` and a changed trade version as `VERSION_STALE`; `commit` passes both through
//! unchanged and never retries, so of N racing commits on one bar exactly one wins. U2.05 owns the
//! SQL implementation; this crate ships none.
//!
//! # Write and lock order
//! Writes follow `contracts/sql/lock_order.txt` and 04-lld/00-contracts-db-ledger.md §3:
//! allocation rows by ascending `bar_id`, then excess entries by ascending `alloc_id`, then the
//! ledger event, which takes `ledger_head`, last. Nothing but `tx.commit()` runs after the append.
//!
//! # Excess
//! Per ADR-004, each new allocation posts `qty_delta = bar weight - package size` on the
//! legal-entity + commodity ledger. A zero delta (bar weight equal to the package) is no excess and
//! is not posted (CR-161); the row is still saved and listed in the event. Units come from the
//! data, so gold and silver take the same path (ADR-007).
//!
//! # Elsewhere
//! Re-allot (`reallot`, U1.24), Path B (`path_b`, U1.25) and the joint `impl AllocService` that
//! delegates to [`Committer::commit`] live outside this module.

mod flow;
mod package_qty_stamp_hook;
mod store;

pub use flow::Committer;
pub use store::{BarMeta, CommitStore, NewAllocation, RunSnapshot, SavedAllocation, TradeVersion};
