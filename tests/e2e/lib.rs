//! M36 toolaah-e2e: golden WA replay, latency and cross-OS suites
//! (03-hld-modules §2). Holdout units add subdirectories with a `mod.rs`;
//! the build script registers them, so nobody edits this file.
#![forbid(unsafe_code)]

include!(concat!(env!("OUT_DIR"), "/mods.rs"));
