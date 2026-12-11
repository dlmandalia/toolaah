//! Thin binary: everything lives in the library (G4 R2). Owned by U2.01.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use toolaah_clock::SystemClock;

fn main() -> ExitCode {
    toolaah_core_bin::app::run(std::env::args(), SystemClock::new())
}
