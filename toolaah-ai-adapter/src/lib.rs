//! M29 toolaah-ai-adapter: `POST /v1/extract`, per-job provider chain,
//! permits and the `mock` provider (03-hld-modules §2).
//!
//! Modules are registered by the build script (`.config/registry.rs`): add
//! `src/<unit>/mod.rs` or `src/<name>.rs` and edit nothing here.
#![forbid(unsafe_code)]

// CR-002: link contract crates on W0 stubs until feature units use them.
use toolaah_ports as _;
use toolaah_types as _;
include!(concat!(env!("OUT_DIR"), "/mods.rs"));

/// Entry point called by the thin `main`. No behaviour until W1 wires it.
pub fn run() {}
