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

// CR-002: link contract crates on W0 stubs until feature units use them.
use toolaah_ports as _;
use toolaah_types as _;
include!(concat!(env!("OUT_DIR"), "/mods.rs"));
