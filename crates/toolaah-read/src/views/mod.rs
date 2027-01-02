//! U1.65 M26 dashboard and pending views (03-hld-modules §2 M26; 02-prd FR-33; paths/read.yaml).
//!
//! `ReadViews` answers `Read::dashboard` and `Read::pending` from a `ReadStore` with keyset pages
//! of 1 to 200 rows, and forwards `status` and `events` to a provider. `MemStore` applies the rules
//! of `v_dashboard_party_period` and `v_pending` (contracts/sql/0100_read_views.sql) in memory;
//! `pg::PgReadStore` reads them from Postgres. Over Postgres the provider is
//! `status_sse::StatusProvider` with `pg::PgStatusStore` (CR-133).
//!
//! CR-224: `pending` starts with the Overview's attention items (`rate_pending`, `delivery_ready`,
//! `stock_import`) from `ReadStore::attention`, then the `v_pending` rows; `decimal` writes e4
//! quantities as decimal text for them and for the status summary.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod cursor;
mod decimal;
mod json;
mod mem;
mod read_views;
mod store;

pub use mem::{MemStore, Side, TradeRecord};
pub use read_views::{MAX_LIMIT, ReadViews};
pub use store::{
    Attention, DashboardKey, DashboardRow, DeliveryReadyRow, PendingRow, ReadStore, StoreFuture,
};

pub(crate) use decimal::e4_decimal;
