# U1.62 defects / send-back

## D1: `toolaah-api` lacks `toolaah-ports`, `toolaah-types` and `sha2` (send back to merger)

- Date: 2026-11-27
- Checked at: `origin/main` = `03e04de` (after #229, U0.0 W0 wave-close, merged)
- Rule: spec requirement 1 (prerequisite check); `04-lld/02-shared-files.md` §1 ("No `[dependencies]` change without CR").

`crates/toolaah-api/Cargo.toml` on `origin/main`:

```toml
[dependencies]
axum = { workspace = true }
hyper = { workspace = true }
serde = { workspace = true }
serde_json = { workspace = true }
tokio = { workspace = true }
tower = { workspace = true }

[dev-dependencies]
async-trait = { workspace = true }
mockall = { workspace = true }
```

- `grep -rn toolaah-ports --include=Cargo.toml .` finds only `contracts/ports/Cargo.toml` (the package itself).
- `Cargo.lock` has no `toolaah-ports` or `toolaah-types` package, and the `toolaah-api` entry lists neither them nor `sha2`.
- The root `Cargo.toml` still has `exclude = ["ops/model-check", "contracts"]` with the note "contracts/{ports,types,clock} build on their own until U0.0 moves them into `members`". #229 merged without that move.

U1.62 needs `DocStore`, `DoService`, `WriteCtx`, `Source`, `DoCreate`, `DocRef` and `Error` from `toolaah-ports`, `DocId` / `TradeId` / `VaultId` / `Version` from `toolaah-types`, the `MockDocStore` / `MockDoService` mocks (feature `mock`) for its tests, and `sha2::Sha256` for the getDocFile `ETag`.

### Needed from the merger (U0.0 or a CR)

In `crates/toolaah-api/Cargo.toml`:

```toml
[dependencies]
toolaah-ports = { path = "../../contracts/ports" }
toolaah-types = { path = "../../contracts/types" }
sha2 = { workspace = true }

[dev-dependencies]
toolaah-ports = { path = "../../contracts/ports", features = ["mock"] }
```

(or the workspace-dependency equivalent), plus any root `Cargo.toml` members/exclude change needed for `contracts/{ports,types}` and the matching `Cargo.lock` update (`checks.sh` runs with `--locked`). All of these files are outside U1.62's owned paths, so the builder did not edit them. No route code was written; the job resumes in round 1 once the dependencies are on `main`.

### Status (2026-11-28, round 2)

- CR-002 (#246, on `origin/main` `396fd71`) added `toolaah-ports`, `toolaah-types` and the `mock`
  dev feature to `crates/toolaah-api/Cargo.toml`, and moved `contracts/{ports,types,clock}` into
  workspace `members`. That part of D1 is closed.
- `sha2` was still missing; see D2.

## D2: `sha2` still missing from `toolaah-api` after CR-002

- Date: 2026-11-28
- Checked at: `origin/main` = `396fd71`, merged into the branch as `0f4fa70`.
- `crates/toolaah-api/Cargo.toml` `[dependencies]` had no `sha2`; the `toolaah-api` entry in
  `Cargo.lock` did not list it. `sha2 = "0.11.2"` is in the root `[workspace.dependencies]`.
- Ruling: feedback-1 (Lakshmana, relayed by Dipen) says not to edit manifests "unless a new gap
  remains after pull". This gap remained, so the builder added the one line
  `sha2 = { workspace = true }` to `crates/toolaah-api/Cargo.toml`, and cargo added `"sha2 0.11.2"`
  to the `toolaah-api` dependency list in `Cargo.lock` (commit `b352f90`). No new crate, version
  or root manifest change.
- Check: `getDocFile` computes its `ETag` with `sha2::Sha256`, and the test
  `docs_do_implements_port_against_mock_get_doc_file` checks the known `abc` digest.
