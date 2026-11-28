//! cargo-fuzz target `parse`: the harness library does the work; a violation aborts.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if toolaah_wa_parse_fuzz::run(data).is_err() {
        std::process::abort();
    }
});
