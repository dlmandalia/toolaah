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

### Resolved (2026-11-28)

CR-002 (PR #246) landed on `main`: `contracts/{ports,types,clock}` are
workspace members, and `crates/toolaah-api/Cargo.toml` depends on
`toolaah-ports` and `toolaah-types`, with `toolaah-ports` `features = ["mock"]`
as a dev-dependency. There is no direct `toolaah-clock` dependency, and none is
needed: `toolaah-ports` re-exports `IstDate` (`pub use toolaah_clock::{..}`), so
the routes name it as `toolaah_ports::IstDate`. The branch merged `origin/main`
(`623f2c3`) and the build went ahead with no manifest edit.
