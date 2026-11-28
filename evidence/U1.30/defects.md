# U1.30 defects (send back to merger)

2026-11-27, job `041-u1-30-m15-toolaah`, round 1, against `origin/main` =
`03e04de` (merge of PR #229, U0.0 W0 integrator).

## D1: `toolaah-ports` is not a dependency of `toolaah-render`

- Spec Requirement 2: if `toolaah-ports` is still not a dependency of
  `toolaah-render` when the build starts, the builder stops, records it here
  and sends it back to the merger. It does not edit a manifest.
- `crates/toolaah-render/Cargo.toml` `[dependencies]`: `bumpalo`,
  `rust_xlsxwriter`, `serde`, `typst`, `typst-pdf`. `[dev-dependencies]`:
  `criterion`, `dhat`, `proptest`. No `toolaah-ports`.
- Root `Cargo.toml`: `exclude = ["ops/model-check", "contracts"]`, so
  `contracts/ports` is not a workspace member either.
  `git grep -l toolaah-ports origin/main -- '*Cargo.toml'` lists only
  `contracts/ports/Cargo.toml`.
- Effect: `DoDoc::render(&self, kind: DocKind, model: &str, template: &Template)
  -> Result<Vec<u8>, RenderErr>` cannot use the port types (Requirement 3), and
  `do_doc_implements_port_against_mock` cannot reach `MockRender`.
- Needed (not owned by U1.30; `04-lld/02-shared-files.md` §1, CR): add
  `contracts/ports` to the workspace and
  `toolaah-ports = { path = "../../contracts/ports" }` to
  `crates/toolaah-render/Cargo.toml` `[dependencies]`, plus
  `toolaah-ports = { ..., features = ["mock"] }` (and `mockall` if the feature
  needs it) under `[dev-dependencies]`, with the matching `Cargo.lock` update.
- Owner: merger / U0.0 (workspace and crate manifests).
- No code under `crates/toolaah-render/src/do_doc/` or `tests/do_doc/` was
  written in this round.

**Status: resolved** (round 2, 2026-11-28). CR-002 (PR #246, `65e7098` on
`main`) made `contracts/ports` a workspace member and added `toolaah-ports` to
`toolaah-render` `[dependencies]`, with the `mock` feature under
`[dev-dependencies]`. The branch merged that `main`; U1.30 edited no manifest.
