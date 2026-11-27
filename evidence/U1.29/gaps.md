# U1.29 gaps

## G1: `toolaah-ports` is not a dependency of `toolaah-render` (Assumption 1)

Checked 2026-11-27 on `origin/main` at `03e04de` (after U0.0, #2, closed).

- `crates/toolaah-render/Cargo.toml` lists only `bumpalo`, `rust_xlsxwriter`,
  `serde`, `typst`, `typst-pdf` (dev: `criterion`, `dhat`, `proptest`).
- The workspace `Cargo.toml` still has `exclude = ["ops/model-check", "contracts"]`,
  so `toolaah-ports` (`contracts/ports`) is not a workspace member and no
  workspace crate depends on it.

Evidence:

```
$ cargo metadata --format-version 1 --no-deps --offline | <filter toolaah-render deps>
['bumpalo', 'rust_xlsxwriter', 'serde', 'typst', 'typst-pdf', 'criterion', 'dhat', 'proptest']
ports in workspace: False
```

Impact: requirement 5 (`impl toolaah_ports::Render`) and the four tests, which
use `Render`, `RenderErr`, `Template` and `DocKind`, cannot compile. Both
manifests and `Cargo.lock` are outside this unit's `owned_paths`, so U1.29 does
not edit them and stops here.

Needed (merger / M00 CR, not this unit):

- add `toolaah-ports = { path = "../../contracts/ports" }` to
  `crates/toolaah-render/Cargo.toml` `[dependencies]` (or move `contracts/*`
  into workspace `members` and use a workspace dependency), and update
  `Cargo.lock`.

This likely blocks every W1 unit that implements a port from `toolaah-ports`.
