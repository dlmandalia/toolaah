//! M38 toolaah-notes: CN/DN notes and qty-cut settle (03-hld-modules §2, ADR-020).
//!
//! CR-039 stub crate (the M00 crate root CR-027 never landed). U2.37 owns
//! `Cargo.toml` and this file from here on.
//!
//! Modules are registered by `build.rs`: add `src/<unit>/mod.rs` or
//! `src/<name>.rs` and edit nothing here.
#![forbid(unsafe_code)]

// CR-002: link contract crates on W0 stubs until feature units use them.
use toolaah_ports as _;
use toolaah_types as _;
include!(concat!(env!("OUT_DIR"), "/mods.rs"));
