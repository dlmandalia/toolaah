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
