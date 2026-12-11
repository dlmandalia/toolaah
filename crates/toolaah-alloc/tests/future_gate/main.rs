//! U2.32 M12 FUTURE gate tests (FR-124, SC-15, G13). Every test lives in `mod future_gate`.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on every mock closure; same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

mod fakes;
mod future_gate;
