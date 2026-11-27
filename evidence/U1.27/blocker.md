# U1.27 blocker: toolaah-docs is missing its contract dependencies

Checked 2026-11-27 against `origin/main` at 03e04de (after the U0.0 W0 integrator merge, #229).

`crates/toolaah-docs/Cargo.toml` still has only `sha2` as a runtime dependency, and the root
`Cargo.toml` still excludes `contracts` from the workspace and has no `toolaah-ports`,
`toolaah-types` or `toolaah-clock` entries. U1.27 may not edit either file (spec Requirement 2,
04-lld/02-shared-files.md §1), so the `DocStore` port cannot be implemented.

## Lines needed in `crates/toolaah-docs/Cargo.toml`

```toml
[dependencies]
sha2 = { workspace = true }
async-trait = { workspace = true }
toolaah-ports = { path = "../../contracts/ports" }
toolaah-types = { path = "../../contracts/types" }

[dev-dependencies]
mockall = { workspace = true }
toolaah-clock = { path = "../../contracts/clock" }
```

- `async-trait` moves from `[dev-dependencies]` to `[dependencies]` (the `DocStore` impl and the
  crate-local `Storage` seam are `#[async_trait]`).
- `toolaah-ports` gives `DocStore`, `DocVersion`, `DocState`, `Error`, `ErrorCode`, `Clock`, `Mono`.
- `toolaah-types` gives `DocId`, `DocVersionId` (not re-exported by `toolaah-ports`).
- `toolaah-clock` (dev only) gives `FakeClock` for the paced-chunk tests; `toolaah-ports` re-exports
  only `Clock`, `IstDate`, `Mono`, `UtcTime`.

If the merger prefers workspace entries instead of path dependencies, the equivalent is adding
`toolaah-ports`, `toolaah-types` and `toolaah-clock` under root `[workspace.dependencies]` with
these paths and using `{ workspace = true }` above. `Cargo.lock` will change either way.

## Escalation

Send to the merger (owner of M00 `Cargo.toml`). U1.27 resumes once these lines are on `origin/main`.
