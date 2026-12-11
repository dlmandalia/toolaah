//! M06 toolaah-commodity: `Units::convert` and commodity rows (03-hld-modules §2).
//! A Postgres loader, `pg::PgUnits`, is built behind the `postgres` feature (CR-085).
//!
//! Modules are registered by `build.rs`: add `src/<unit>/mod.rs` or
//! `src/<name>.rs` and edit nothing here.
#![forbid(unsafe_code)]

// CR-002: link contract crates on W0 stubs until feature units use them.
use toolaah_ports as _;
use toolaah_types as _;
include!(concat!(env!("OUT_DIR"), "/mods.rs"));
