//! M10 receipt: weight tolerance (FR-15), bar no. on every bar (FR-51), stock only after
//! receipt (FR-103) (U1.18; 03-hld-modules §2 M10).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Every method returns the fixed port `Error` (04-lld/00-error-codes §1), as in
// contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod service;
mod store;

pub use service::ReceiptService;
pub use store::{NewBar, NewReceipt, ReceiptContext, ReceiptStore};
