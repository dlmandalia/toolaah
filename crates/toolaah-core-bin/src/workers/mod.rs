//! Worker registry (U0.9). `build.rs` registers every `workers/*.rs` ordered
//! by its `//! ORDER: nn` header, then file name, and generates
//! `for_each_worker!`. A worker unit adds its own file and never edits this one.

include!(concat!(env!("OUT_DIR"), "/workers_mods.rs"));
