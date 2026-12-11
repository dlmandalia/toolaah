//! CR-092 shared skip helper for the pg test suites, included by `#[path]` (one include per test
//! target). With `TOOLAAH_REQUIRE_PG=1` (the gate sets it) a test that would skip for want of a
//! database panics instead; with the variable unset or any other value it prints the skip line
//! and the caller returns, as before.

/// True when `value` (the `TOOLAAH_REQUIRE_PG` value) is exactly `1`.
pub fn required(value: Option<&str>) -> bool {
    value == Some("1")
}

/// Prints `line` and returns, or panics naming `TOOLAAH_REQUIRE_PG=1` and `line` in require mode.
pub fn skip(line: &str) {
    if required(std::env::var("TOOLAAH_REQUIRE_PG").ok().as_deref()) {
        panic!("TOOLAAH_REQUIRE_PG=1: a pg test may not skip: {line}");
    }
    println!("{line}");
}
