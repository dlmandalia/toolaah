//! U1.64 M25 edge stack, read/health and settings route tests (FR-1, NFR-2), and the CR-140
//! deadline classes. Every test name has `edge_read`.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on every mock closure; same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

mod classes;
mod errors;
mod fakes;
mod fr_1;
mod nfr_2;
mod port;
mod root_alias;
