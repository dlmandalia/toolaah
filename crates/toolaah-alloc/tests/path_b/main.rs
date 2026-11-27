//! U1.25 M12 Path B tests (FR-112, FR-113, FR-114). Every test lives in `mod path_b`.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on every mock closure; same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

mod fakes;
mod path_b;
