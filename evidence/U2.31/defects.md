# U2.31 defects (missing prerequisites)

Checked 2026-12-04 against `origin/main` `8b698c5`.

## D1: `proptest` is not a dev-dependency of `toolaah-stock` (open, not blocking)

`proptest` is a workspace dependency (root `Cargo.toml`), but
`crates/toolaah-stock/Cargo.toml` does not list it in `[dev-dependencies]`, and
that file is outside this unit's `owned_paths`. AT-FR-125-d (07a-test-plan-annex)
is a property test, so `tests/peti/main.rs` covers it with a deterministic sweep
instead: every `qty` e4 value from 1 to 3,000,000, the `u32` overflow boundary,
values up to `i64::MAX`, and entered counts 1..=1000 plus `u32::MAX`, checked
against an exact `i128` ceiling.

Fix (owner: the merger / M00 CR): add `proptest = { workspace = true }` to
`[dev-dependencies]` in `crates/toolaah-stock/Cargo.toml`, then turn
`peti::at_fr_125_d` into a real proptest.

## D2: Windows run uses WSL2 cargo (open, not blocking)

This host has no Windows-native cargo, so `windows.log` runs cargo in WSL2
launched from Windows PowerShell, against a fresh Windows git clone of the
branch with CRLF files (same approach as `evidence/U2.37/windows.log`).
