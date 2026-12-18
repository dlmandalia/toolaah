//! Thin binary: everything lives in the library (G4 R2). Owned by U2.01.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use toolaah_clock::SystemClock;
#[cfg(feature = "test-clock")]
use toolaah_clock::{Clock, FakeClock};

#[cfg(not(feature = "test-clock"))]
fn main() -> ExitCode {
    toolaah_core_bin::app::run(std::env::args(), SystemClock::new())
}

/// CR-120: a `test-clock` build also builds the `FakeClock`, started at the system wall time;
/// `run_test_clock` uses it only when `site = "test"`, and with `TOOLAAH_TEST_REAL_CLOCK=1` only
/// for `POST /v1/test/clock`, the app then running on `sys` (CR-183, D-663).
#[cfg(feature = "test-clock")]
fn main() -> ExitCode {
    let sys = SystemClock::new();
    let fake = FakeClock::new(sys.now_utc());
    toolaah_core_bin::app::run_test_clock(std::env::args(), sys, fake)
}
