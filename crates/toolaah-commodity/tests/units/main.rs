//! U1.9 M06 `Units` tests (02-prd FR-34, FR-38, FR-39, FR-77, FR-97; 07-test-plan).
//! Every test path contains `units`, so `cargo nextest run -p toolaah-commodity -E 'test(/units/)'` selects all of them.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod units_fixtures;
mod units_fr;
mod units_port;
