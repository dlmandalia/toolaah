//! U1.66 M26 status reader and SSE fan-out hub (03-hld-modules §2 M26; 02-prd FR-62, NFR-2).
//!
//! `StatusReader` serves `status` of the `Read` port: a read-only keyset page over
//! `v_trade_position` (contracts/sql/0105) through the `StatusStore` seam. Its Postgres impl is
//! `pg::PgStatusStore` (CR-133). `StatusProvider` is the `Read` provider `views::ReadViews`
//! forwards `status` to; it answers `events` with `INTERNAL` until an events store exists
//! (evidence/CR-133/defects.md). `SseHub` is the in-process fan-out of re-allot results to SSE
//! streams (04-lld/00-contracts-api §4); it holds no DB connection.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod hub;
mod provider;
mod reader;

pub use hub::{
    HEARTBEAT, MAX_FRAME_BYTES, MAX_STREAMS, PING_FRAME, QUEUE_DEPTH, REPLAY_DEPTH, SseHub,
    SseStream,
};
pub use provider::StatusProvider;
pub use reader::{MAX_LIMIT, PositionRow, StatusReader, StatusStore, StoreFuture};
