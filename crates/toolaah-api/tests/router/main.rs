//! CR-045 / CR-049 M25 router: the eleven route files under `/v1` through `router::router`, the
//! port slots on `AppState`, and the unset-slot rules (503 BUSY, 401 for an unset `BridgeAuth`,
//! bearer first on `/wa/*`). Every test name has `router`.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on every mock closure; same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

mod auth;
mod fakes;
mod reach;
mod sse;
mod unset;
