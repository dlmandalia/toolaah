//! U1.7 M05 party service core (03-hld-modules §2 M05; 02-prd FR-105, FR-4).
//!
//! Covers `create`, `edit` and `add_gst_co` of the `PartyService` port as `PartyCore`, plus the
//! FR-105 resolver `PartyCore::trade_gst_co` (one GST company per trade). Storage goes through the
//! `PartyStore` seam; its Postgres impl and the `impl PartyService` live with the wave integrator.
//! `add_alias`, `add_number` and `AliasMatcher` are in `numbers_alias` (U1.8).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod party_core;
mod store;

pub use party_core::PartyCore;
pub use store::{CondWrite, PartyRecord, PartyStore, StoreFuture};
