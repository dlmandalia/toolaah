//! U2.54 M26 FR-157 pending-delivery report: query, runner, HTTP param guard and WA grammar
//! (04-lld/10-delta-v053-{data,api,budgets}.md v0.5; FR-157, FR-158, FR-159, FR-56, FR-55, FR-17,
//! FR-2, NFR-2; errors 2026, 2027, 3007 in 04-lld/00-error-codes-2.md).
//!
//! One GROUPING SETS statement (`report.sql`) over `trade`, `trade_delivery_v` (0216) and, for the
//! CR-062 `netted` term and net short rows, `delivery_net_trade` and `delivery_net_alloc_v` (0217;
//! 04-lld/12-delta-v061-api.md §7) runs in one READ ONLY REPEATABLE READ transaction with the actor lookup, behind a 2-permit semaphore with a
//! 2 s acquire cap and a 2 s statement timeout. A timeout or a missed permit is 3007 with no rows.
//! The Postgres adapter for `ReportStore`, the FR-2 audit sink and the `toolaah-party::jid_lookup`
//! resolver adapter belong to the wave integrator (evidence/U2.54/defects.md).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod error;
mod grammar;
mod json;
mod report;
mod runner;
mod store;

pub use error::ReportError;
pub use grammar::{
    ACCEPTED_TOKENS, FORBIDDEN_PARAMS, forbidden_param, is_report_command, normalize_command,
};
pub use report::{CommodityLine, DateRow, Grand, Report, Section};
pub use runner::{
    ACQUIRE_WAIT, ActorResolver, Entry, PendingDelivery, REPORT_PERMITS, ReportAudit,
    STATEMENT_TIMEOUT, Scope, WaReply,
};
pub use store::{
    BEGIN_SQL, GroupRow, REPORT_SQL, ReportStore, ReportTx, STATEMENT_TIMEOUT_SQL, StoreError,
};
