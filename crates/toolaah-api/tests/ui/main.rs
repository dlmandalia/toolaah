//! CR-207 built UI: `router::router_with_ui` over a synthetic static directory serves `/`, client
//! routes and `/assets/*`, closes traversal, and leaves `/v1`, `/healthz` and `/readyz` as
//! `router::router` answers them. Every test name has `ui`.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err fires
// on every mock closure; same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

mod api;
mod fakes;
mod serve;
mod traversal;
