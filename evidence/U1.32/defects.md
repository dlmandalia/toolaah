# U1.32 defects: missing manifest entries

U1.32 (M15 one-party allotment Excel, FR-115) is blocked. The unit's spec
(requirement 11) needs four entries in `crates/toolaah-render/Cargo.toml`, and
none of them are there on `main` at `03e04de`. U1.32 may not add them itself:
`04-lld/02-shared-files.md` row "crate `Cargo.toml` (per crate)" says "No
`[dependencies]` change without CR", and the row for root `Cargo.toml` and
`Cargo.lock` says "A new dep = CR-nnn, batched by M00".

## Missing entries

| # | Crate | Section | Entry | Feature | Needed for |
|---|---|---|---|---|---|
| 1 | `toolaah-render` | `[dependencies]` | `toolaah-ports = { path = "../../contracts/ports" }` | none | `DocKind`, `Template`, `RenderErr` in the `render_allotment` signature |
| 2 | `toolaah-render` | `[dependencies]` | `serde_json = { workspace = true }` | none | parsing the model JSON and `template.xlsx_layout` |
| 3 | `toolaah-render` | `[dev-dependencies]` | `toolaah-ports = { path = "../../contracts/ports", features = ["mock"] }` | `mock` | `toolaah_ports::MockRender` in `allot_xlsx_implements_port_against_mock` |
| 4 | `toolaah-render` | `[dev-dependencies]` | an xlsx/zip reader, e.g. `calamine = { workspace = true }` (already in `[workspace.dependencies]`) or `zip` (in `Cargo.lock` via `rust_xlsxwriter`, not in `[workspace.dependencies]`) | none | reading the produced xlsx back in the AT-FR-115-a and formula-safety tests |

## Notes for M00

- `serde_json`, `mockall` and `calamine` are already in root
  `[workspace.dependencies]`; `zip` is not. Entry 4 picked as `calamine`
  needs no root change.
- `toolaah-ports` lives in `contracts/ports`, which root `Cargo.toml`
  `exclude`s from the workspace, so the entry is a path dependency. Its
  `mock` feature (`mock = ["dep:mockall"]`) already exists.
- No crate in `crates/` depends on `toolaah-ports` yet, so U1.29 to U1.31 in
  the same crate likely need entries 1 and 3 as well.

## Not done

As the spec requires, there is no workaround on this branch: no hand-written
JSON parser, no local copy of the port types, no zip parser, and no edit to
`crates/toolaah-render/Cargo.toml`, `Cargo.toml` or `Cargo.lock`.
`crates/toolaah-render/src/allot_xlsx/mod.rs` is still the U0.9 stub.
