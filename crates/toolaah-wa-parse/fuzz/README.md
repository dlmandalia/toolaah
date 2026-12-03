# toolaah-wa-parse fuzz (U1.56, M23)

One cargo-fuzz target, `parse`: every WA reader must return `Ok` or a typed `ParseErr`,
never panic, and leave its inputs unchanged. Fuzzing runs on Linux/WSL only (nightly).

WSL (Linux):

```
cd /mnt/c/toolaah-wt/U1.56
cd crates/toolaah-wa-parse/fuzz
cargo +nightly fuzz run parse -- -max_total_time=300
```

Windows pwsh:

```
Set-Location C:\toolaah-wt\U1.56
wsl -d Ubuntu -- bash -lc "cd /mnt/c/toolaah-wt/U1.56/crates/toolaah-wa-parse/fuzz; cargo +nightly fuzz run parse -- -max_total_time=300"
```

Harness tests (no fuzzer engine): `cargo +nightly test` from this folder.

- Seeds live in `corpus/parse/` and their names start with `seed-`. Other files there are
  fuzzer output and are git-ignored. The input layout is in the `src/lib.rs` module doc.
- The reader list lives in `src/readers.rs`, the only file that names reader functions.
- When the integrator adds `impl WaParse`, add one `TEXT_READERS` line in `src/readers.rs`,
  such as `("wa_parse", |text, ctx| Impl.parse(text, ctx))`. `check_port` already accepts
  any `P: WaParse + ?Sized`.
