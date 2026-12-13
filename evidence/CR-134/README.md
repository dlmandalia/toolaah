# CR-134 evidence: `WaParser`, the one `impl WaParse` for M23 (D-614)

- **Date:** 2026-12-13 16:00 UTC to 2026-12-14 (`checks.sh` waited on a busy shared build host)
- **Host:** WSL2 (Linux 6.6.87.2-microsoft-standard-WSL2, x86_64) on the Windows PC. WSL2 counts
  as the Windows host. `rustc 1.100.0`; the fuzz crate on `cargo 1.102.0-nightly`.
- **Branch:** `factory/375-cr-134-d-614` (base `origin/main` `f85a1c2f`)

## Result

`toolaah_wa_parse::wa_parser::WaParser` is the only type in `crates/toolaah-wa-parse/src` that
implements `toolaah_ports::WaParse`. It runs number_kind, total, more, qty_cut and booking in
that order and routes the result with `groups::route` (FR-60, FR-109). All 11 `wa_parser` tests
pass, and the rest of the crate's suite still passes (`test-run.txt`). Both stubs fail the suite
(`stub-run.txt`). `src/wa_parser/mod.rs` has 100% line coverage (`coverage.txt`). The fuzz
harness tests pass with the new `TEXT_READERS` entry (`fuzz-harness.txt`), and
`factory/checks.sh` passes (`checks.txt`).

## Steps run (from the worktree root)

1. `cargo test -p toolaah-wa-parse`: every test target passes, `wa_parser` 11/11
   (`test-run.txt`).
2. Red check (stubs not committed): the body of `WaParser::parse` was replaced, and
   `cargo test -p toolaah-wa-parse --test wa_parser` was run once for each stub
   (`stub-run.txt`):
   - `Err(ParseErr::Unknown)`: 8 of 11 failed;
   - `booking::parse(text, ctx)`: 9 of 11 failed.

   The module was restored byte for byte (`cmp` with a saved copy) before the other steps.
3. `cargo llvm-cov -p toolaah-wa-parse --summary-only`: `wa_parser/mod.rs` has 42 lines with
   0 missed, so 100.00% (`coverage.txt`). The one missed line in the crate total is in
   `qty_cut/mod.rs`, which this CR does not touch.
4. `cd crates/toolaah-wa-parse/fuzz && cargo +nightly test`: 2 unit and 5 harness tests pass.
   The harness runs every `TEXT_READERS` entry, `wa_parser::WaParser` included, over the seed
   corpus (`fuzz-harness.txt`).
5. `cargo clippy -p toolaah-wa-parse --all-targets -- -D warnings`: exit 0. The only output is
   the existing cargo manifest note about the unused `arrayvec` and `bumpalo` dependencies.
6. `bash factory/checks.sh` (the main checkout's copy, as the gate runs it): exit 0
   (`checks.txt`).

## Findings

1. **Not wired yet.** `crates/toolaah-core-bin` still does not depend on `toolaah-wa-parse`, and
   the `wa_parse` slot in `crates/toolaah-core-bin/src/wire/wa.rs` is still unset
   (evidence/U2.08/defects.md D2). Both are outside this CR's owned paths and stay out of
   scope. Core can build `Arc<dyn WaParse>` with `Arc::new(WaParser::new(GroupConfig::new(..)))`
   (test `wa_parser_is_an_arc_dyn_wa_parse`).
2. **Possible product decisions** (spec Assumptions): a qty cut is taken in either group because
   `groups::table::KINDS` has no `qty_cut` row, and an unpriced `trade` in LKS Delivery is
   `Unknown` (the allotment-request shape), not `WrongGroup`.

## No secret values

This CR reads no settings or secret files, and no file here holds a password, token or key.
`checks.sh` exports `TOOLAAH_TEST_PG_URL` from a local file and never prints it:
`grep -cF` of that URL, and of its password, over `checks.txt` both give 0.
