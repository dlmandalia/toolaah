//! U3.24 M38 settle bench (F3 / C-1, G7; 04-lld/05-delta-v027-budgets.md §4). Red stage:
//! the self-test checks exist, the bench body does not yet.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::float_arithmetic
)]

use std::path::PathBuf;
use std::process::ExitCode;

use toolaah_notes as _;
use toolaah_ports as _;
use toolaah_types as _;

fn repo_root() -> PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
        .join("../..")
}

/// AT-FR-126-a under bench conditions plus the outage retry.
fn at_fr_126_a() -> Result<(), String> {
    Err("bench body not written".to_owned())
}

fn settle_bench_gate_scripts_exist() -> Result<(), String> {
    for rel in ["run.sh", "run.ps1", "README.md", "latency_gate.py"] {
        let path = repo_root().join("ops/bench/settle").join(rel);
        if !path.is_file() {
            return Err(format!("{} is missing", path.display()));
        }
    }
    Ok(())
}

fn settle_bench_records_fields() -> Result<(), String> {
    Err("bench body not written".to_owned())
}

fn main() -> ExitCode {
    let checks: [(&str, fn() -> Result<(), String>); 3] = [
        ("AT-FR-126-a", at_fr_126_a),
        (
            "settle_bench_gate_scripts_exist",
            settle_bench_gate_scripts_exist,
        ),
        ("settle_bench_records_fields", settle_bench_records_fields),
    ];
    let mut failed = 0_u32;
    for (name, check) in checks {
        match check() {
            Ok(()) => println!("test {name} ... ok"),
            Err(e) => {
                println!("test {name} ... FAILED: {e}");
                failed += 1;
            }
        }
    }
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
