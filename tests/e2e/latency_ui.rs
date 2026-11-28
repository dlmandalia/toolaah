//! M36 U3.02c registration shim (holdout lane, ADR-024 ruling on #168).
//!
//! `.config/registry.rs` registers only `<name>/mod.rs` or `<name>.rs`
//! directly under the crate root, and `tests/e2e/latency/mod.rs` belongs to
//! U3.02a (ruling on #166). This file builds `latency/ui/` without touching
//! that file. When `tests/e2e/latency/mod.rs` declares `pub mod ui;`, delete
//! this file in the same change so the suite is not compiled twice.

#[path = "latency/ui/mod.rs"]
pub mod ui;
