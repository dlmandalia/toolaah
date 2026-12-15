//! U1.23 M12 allocation commit tests: AT-NFR-16-a, AT-NFR-24-a, AT-FR-85-a, the port order
//! against mocks, and one zero-writes case per failure point. Run with `-E 'test(/commit/)'`.
// `Error` is >= 256 bytes by contract (04-lld/00-error-codes §1); allowed in tests (ports README).
#![allow(clippy::result_large_err)]

mod bar_cap;
mod errors;
mod fr124;
mod fr85;
mod package_qty_stamp_hook;
mod port_mock;
mod race;
mod reject;
mod support;
