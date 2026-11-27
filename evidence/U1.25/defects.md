# U1.25 defects (missing prerequisites)

Checked 2026-11-27 against `origin/main` `03e04de` (after U0.0, PR #229).

## D1: `toolaah-alloc` has no `toolaah-ports` dependency (blocks the unit)

Spec requirement 1: "If the crate lacks `toolaah-ports`, or its `mock` feature
for dev, when the build starts, write `evidence/U1.25/defects.md` and send the
job back to the merger. Do not add the dependency."

- `crates/toolaah-alloc/Cargo.toml` at `03e04de`:
  ```
  [dependencies]
  tokio = { workspace = true }

  [dev-dependencies]
  async-trait = { workspace = true }
  mockall = { workspace = true }
  ```
- `grep -rn toolaah-ports crates/ Cargo.toml` finds nothing: no workspace crate
  depends on the ports crate.
- Root `Cargo.toml` still has `exclude = ["ops/model-check", "contracts"]`,
  with the comment "contracts/{ports,types,clock} build on their own until U0.0
  moves them into `members`". U0.0 did not move them.

Every part of the unit needs `toolaah-ports` (`AllocService`, `Ingest`,
`AliasMatcher`, `Units`, `Db`, `Tx`, `Ledger`, `Clock`, `Error`, `ErrorCode`,
`FieldErr`, the DTOs) and its `mock` feature for tests (`MockIngest`,
`MockAliasMatcher`, `MockUnits`, `MockDb`, `MockTx`, `MockLedger`, `FakeClock`).

Fix (owner: M00 / U0.0 follow-up, not this unit): in
`crates/toolaah-alloc/Cargo.toml` add `toolaah-ports` (path
`../../contracts/ports`) to `[dependencies]` and `toolaah-ports` with
`features = ["mock"]` to `[dev-dependencies]` (plus `toolaah-types` /
`toolaah-clock` if M00 wants them named directly), and update `Cargo.lock`.
Then re-run job `036-u1-25-m12-toolaah`; the spec needs no other change.

## D2: `tools/cov-hot` is not on `main`

`tools/` holds only `codegen/` and `ui-fidelity/`. Spec requirement 12 falls
back to a locally installed `cargo llvm-cov`. Not blocking; owner: Lakshmana
(`tools/`).
