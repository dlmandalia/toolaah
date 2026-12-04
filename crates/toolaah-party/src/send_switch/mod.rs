//! U2.40 M05 per-party send switch, default OFF (02-prd-channels FR-132;
//! 04-lld/06-delta-v032-data §1, §3).
//!
//! `party_send_switch` holds one `send_on` and `version` per party. A party with no row is OFF at
//! version 1. B2: ON is set only by an explicit `SendSwitchCore::set` (Settings, via U2.45), never
//! automatically; saving a contact (FR-75) keeps it OFF. A flip bumps `version`. `may_send` fails
//! closed: a missing row, an OFF row or a store error all answer no. G3: contacts have no switch;
//! the switch is per party only. Storage goes through the `SendSwitchStore` seam; its Postgres
//! impl belongs to the wave integrator.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod store;
mod switch_core;

pub use store::{SendSwitch, SendSwitchStore};
pub use switch_core::SendSwitchCore;
