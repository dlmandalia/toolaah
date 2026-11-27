//! M35 toolaah-metrics: latency, RSS and AI cost metrics (03-hld-modules §2).
//!
//! Modules are registered by `build.rs`: add `src/<unit>/mod.rs` or
//! `src/<name>.rs` and edit nothing here.
#![forbid(unsafe_code)]

include!(concat!(env!("OUT_DIR"), "/mods.rs"));
