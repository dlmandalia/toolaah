//! M02 toolaah-ledger: event ledger `append`, `reverse`, `verify_chain` (03-hld-modules §2).
//!
//! Modules are registered by `build.rs`: add `src/<unit>/mod.rs` or
//! `src/<name>.rs` and edit nothing here.
#![forbid(unsafe_code)]

include!(concat!(env!("OUT_DIR"), "/mods.rs"));
