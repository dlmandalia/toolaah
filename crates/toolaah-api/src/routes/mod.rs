//! Route registry (U0.9). `build.rs` registers every `routes/*.rs` in file
//! name order; a route unit adds its own file and never edits this one.

include!(concat!(env!("OUT_DIR"), "/routes_mods.rs"));
