//! M36 latency suites (04-lld/03-w3.md §3; layout 02-layout-w2w3.md §3).
//! One subdirectory per unit: `ai/` is U3.02b (cloud and local AI paths).
//! U3.02a is `lib/` (the shared harness: sample record t0..t7, nearest-rank
//! percentiles, per-hop histograms, gates, `summary.json`) and `code_file/`
//! (code and file paths). U3.02c (`ui/`) adds its own line here.

pub mod ai;
pub mod code_file;
pub mod lib;
