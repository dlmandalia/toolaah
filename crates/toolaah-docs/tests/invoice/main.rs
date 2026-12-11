//! U2.52 M14 invoice txn tests (FR-152, FR-155, FR-156; 04-lld/09-delta-v048-txn.md §1-§3, §6,
//! §8; 09-delta-v048-data.md §4). Every test name starts with `invoice_`, so the gate filter
//! `cargo test -p toolaah-docs -- invoice` runs them all.
// `toolaah_ports::Error` is >= 256 bytes by contract (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod bars;
mod bind_prompt;
mod confirm;
mod do_block;
mod errors;
mod extra_billed_event_hook;
mod first_current;
mod ingest;
mod lint;
mod net_line;
mod posted;
mod sheet_mirror;
mod support;
mod triggers;
