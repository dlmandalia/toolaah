//! U2.40 M05 party contacts 1:N (02-prd-channels FR-74; 04-lld/06-delta-v032-data §1, §3).
//!
//! A party has 1..n WA numbers in `party_contact`, each with a nickname and its source msg id.
//! `number` is stored and compared in the FR-74 `normalize_number` form (#962), and
//! `(party_id, number)` is unique; the same number under another party is its own row and nothing
//! is merged. G3: a contact carries no switch of any kind. B2: saving a contact (including the
//! FR-75 "ask, then save the reply" path) never creates or changes a party's switch. Storage goes
//! through the `ContactStore` seam; its Postgres impl belongs to the wave integrator.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod contacts_core;
mod store;

pub use contacts_core::ContactsCore;
pub use store::{Contact, ContactId, ContactInsert, ContactStore, NewContact};
