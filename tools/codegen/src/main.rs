//! toolaah M00 code generator (U0.10). See README.md.
//!
//! - `codegen generate --out <dir>` writes `crates/toolaah-api/src/gen/` into `<dir>`.
//! - `codegen check-fixtures` validates `contracts/fixtures/**` against the contract.
//!
//! Inputs are found relative to this package, never the current directory.
#![forbid(unsafe_code)]

mod check;
mod contract;
mod rust;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use contract::Contract;

const USAGE: &str = "usage: codegen generate --out <dir> | codegen check-fixtures";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let result = match args.as_slice() {
        ["generate", "--out", out] => generate(&root, Path::new(out)),
        ["check-fixtures"] => check_fixtures(&root),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    result.unwrap_or_else(|e| {
        eprintln!("codegen: {e}");
        ExitCode::FAILURE
    })
}

fn generate(root: &Path, out: &Path) -> Result<ExitCode, String> {
    refuse_contracts(root, out)?;
    let files = rust::generate(&Contract::load(root)?)?;
    fs::create_dir_all(out).map_err(|e| format!("creating {}: {e}", out.display()))?;
    for (name, text) in &files {
        let path = out.join(name);
        fs::write(&path, text).map_err(|e| format!("writing {}: {e}", path.display()))?;
    }
    println!("codegen: wrote {} files to {}", files.len(), out.display());
    Ok(ExitCode::SUCCESS)
}

/// The inputs under `contracts/` are read-only; never write there.
fn refuse_contracts(root: &Path, out: &Path) -> Result<(), String> {
    let cwd = std::env::current_dir().map_err(|e| format!("current directory: {e}"))?;
    let mut probe: PathBuf = cwd.join(out);
    while !probe.exists() {
        if !probe.pop() {
            return Ok(());
        }
    }
    let probe = fs::canonicalize(&probe).map_err(|e| format!("{}: {e}", probe.display()))?;
    let contracts = root.join("contracts");
    let contracts =
        fs::canonicalize(&contracts).map_err(|e| format!("{}: {e}", contracts.display()))?;
    if probe.starts_with(&contracts) {
        return Err(format!(
            "refusing to write under contracts/ ({})",
            out.display()
        ));
    }
    Ok(())
}

fn check_fixtures(root: &Path) -> Result<ExitCode, String> {
    let fails = check::check_fixtures(&Contract::load(root)?)?;
    if fails.is_empty() {
        println!("check-fixtures: ok");
        return Ok(ExitCode::SUCCESS);
    }
    for (file, msg) in &fails {
        eprintln!("FAIL {file}: {msg}");
    }
    let files: BTreeSet<&String> = fails.iter().map(|(file, _)| file).collect();
    eprintln!(
        "check-fixtures: {} failure(s) in {} file(s):",
        fails.len(),
        files.len()
    );
    for file in files {
        eprintln!("  {file}");
    }
    Ok(ExitCode::FAILURE)
}
