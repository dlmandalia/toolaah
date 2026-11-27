# U1.29 gaps

## G1: `toolaah-ports` is not a dependency of `toolaah-render` (Assumption 1) - RESOLVED

Status: resolved by CR-002 (PR #246, merged to `main` at `65e7098`). Round 2
merged that `main` into this branch. `crates/toolaah-render/Cargo.toml` now has
`toolaah-ports = { workspace = true }` (dev: with `features = ["mock"]`), and
`contracts/ports` is a workspace member. U1.29 edited no manifest.

Original finding (round 1, 2026-11-27, `origin/main` at `03e04de`, after U0.0,
#2, closed):

- `crates/toolaah-render/Cargo.toml` listed only `bumpalo`, `rust_xlsxwriter`,
  `serde`, `typst`, `typst-pdf` (dev: `criterion`, `dhat`, `proptest`).
- The workspace `Cargo.toml` had `exclude = ["ops/model-check", "contracts"]`,
  so `toolaah-ports` (`contracts/ports`) was not a workspace member and no
  workspace crate depended on it.

Impact at the time: requirement 5 (`impl toolaah_ports::Render`) and the four
tests could not compile, and both manifests and `Cargo.lock` are outside this
unit's `owned_paths`, so the unit stopped until the merger fixed it.

## Notes (no gap)

- `cargo nextest` is not installed on this host; the evidence logs use
  `cargo test -p toolaah-render --test world`, which runs the same tests.
- The Windows host has no Rust toolchain; `windows.log` runs the commands in
  WSL from PowerShell, as earlier units did (WSL2 counts as the Windows host).
