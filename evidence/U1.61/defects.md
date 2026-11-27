# U1.61 defects

## D1: toolaah-api cannot reach the ports (blocker, 2026-11-27)

U1.61 (#74) builds axum routes over `StockService` / `AllocService` and tests
them against `MockStockService` / `MockAllocService`. The crate cannot name
those types on `origin/main` at `03e04de`:

- `crates/toolaah-api/Cargo.toml` has no `toolaah-ports`, `toolaah-types` or
  `toolaah-clock` dependency, and no dev-dependency on `toolaah-ports` with
  the `mock` feature.
- The root `Cargo.toml` still has `exclude = ["ops/model-check", "contracts"]`,
  so `contracts/{ports,types,clock}` are not workspace members.

Both manifests are outside U1.61's owned paths (spec requirement 1), so the
build stopped before any route code was written.

### Needed from the merger (U0.0 / ADR-011 pre-stage)

In `crates/toolaah-api/Cargo.toml`:

```toml
[dependencies]
toolaah-ports = { path = "../../contracts/ports" }
toolaah-types = { path = "../../contracts/types" }
toolaah-clock = { path = "../../contracts/clock" }

[dev-dependencies]
toolaah-ports = { path = "../../contracts/ports", features = ["mock"] }
```

or the equivalent workspace entries once `contracts` moves into `members`,
plus the matching `Cargo.lock` update. Re-queue U1.61 after that lands.
