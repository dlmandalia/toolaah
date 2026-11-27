//! Wire registry (U0.9). `build.rs` registers every `wire/*.rs` ordered by
//! its `//! ORDER: nn` header, then file name, and generates
//! `for_each_wire!`. A wire unit adds its own file and never edits this one.

include!(concat!(env!("OUT_DIR"), "/wire_mods.rs"));
