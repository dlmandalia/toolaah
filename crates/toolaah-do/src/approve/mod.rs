#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo, clippy::unimplemented, clippy::indexing_slicing)]
//! U1.36 M16 DO approve (03-hld-modules §2 M16; 02-prd FR-5; AT-FR-5-a).
//!
//! FR-5 rules:
//! - Ask first, zero writes: `DoApprove::ask` opens a `do` ask in the WA group through `Asks::open`
//!   (its own txn). It reads the DO in a txn it drops uncommitted, and never marks, appends or commits.
//! - Any member: `DoApprove::approve` accepts any non-empty sender, a WA number or `ui`. There is no
//!   role, allow-list or owner rule, and `ctx.source` refuses nothing.
//! - Sender audited: the `do.approve` ledger event carries `ctx.actor` and `ctx.msg_id` and is appended
//!   in the same txn as the state change, last before the single commit (ledger_head is locked last).
//! - Approve once: a repeat returns the stored `DocRef` and records no second approver.
//!
//! State mapping (sql/0004 `doc_version.state`): `DRAFT` -> `ISSUED`; `ISSUED` and `SENT` count as
//! already approved; `SUPERSEDED` is `BLOCKED_DO`. A doc that is not a DO is `NOT_FOUND`.
//!
//! The reply text and the approval word are parsed by M24/M20, not here. The wave integrator wires
//! `ApproveStore` to Postgres (`doc` then `doc_version` `FOR UPDATE`) and delegates
//! `DoService::approve` to `DoApprove::approve` in one line.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod do_approve;
mod store;

pub use do_approve::DoApprove;
pub use store::{ApproveStore, DoRow};
