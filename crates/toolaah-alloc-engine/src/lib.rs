//! M11 toolaah-alloc-engine: pure allocation solver: FIFO, least excess, pins (03-hld-modules §2).
//!
//! Modules are registered by `build.rs`: add `src/<unit>/mod.rs` or
//! `src/<name>.rs` and edit nothing here.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

include!(concat!(env!("OUT_DIR"), "/mods.rs"));
