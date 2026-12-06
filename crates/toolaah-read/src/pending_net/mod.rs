//! U2.65 M26 FR-157 net pending term and working line (04-lld/12-delta-v061-api.md §7; data §1
//! 0214, 0216, 0217; FR-157, FR-163).
//!
//! `NET_TERM_SQL` reads the live-net members (booked, delivered, alloc, netted) over the same
//! grouping sets as `pending_delivery/report.sql`. It runs inside the `pending_delivery` report
//! transaction (READ ONLY REPEATABLE READ, 2 s statement timeout, 2 permits), so this module adds
//! no transaction, runner, semaphore or store trait. [`WorkingLine::merge`] adds the net term to
//! the non-member line: `booked - delivered - netted = pending`, exact in i64. CR-062 wires it into
//! the report; CR-066 renders `netted`.

mod line;
mod report;

pub use line::{NetOverflow, WorkingLine};
pub use report::{NetLine, NetReport, NetRow, NetSection};

/// The live-net term statement; `$1` is the party id or null. One plain SELECT, no row-lock clause.
pub const NET_TERM_SQL: &str = include_str!("net_term.sql");
