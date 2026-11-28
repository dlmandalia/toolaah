# U1.46 defects (send back to merger)

## Missing crate dependencies (U0.0 prerequisite)

### Round 1: 2026-11-27, `origin/main` 03e04de

`crates/toolaah-outbox/Cargo.toml` had only `tokio` (deps) and `async-trait`, `mockall`
(dev-deps), and the root `Cargo.toml` excluded `contracts`. The job stopped; no code was written.

### Round 2: 2026-11-28, `origin/main` ca6171d (after CR-002 #246 and CR-003)

CR-002 made `contracts/{ports,types,clock}` workspace members and gave the crate `toolaah-ports`
(with `mock` for dev) and `toolaah-types`. A gap remained after the pull:

- `serde_json`: missing; needed to validate `payload` as JSON (spec Requirement 1, 5).
- `toolaah-clock`: missing as a direct dependency; `toolaah-ports` re-exports `Clock`, `Mono` and
  `UtcTime` but not `FakeClock`, which the tests need.
- `async-trait`: only a dev-dependency; `impl Outbox for Queue` and the `OutboxStore` seam use
  `#[async_trait]` in library code.

Per the 2026-11-28 ruling in the job feedback ("do not edit workspace manifests unless a new gap
remains after pull"), U1.46 added these three to `[dependencies]` of
`crates/toolaah-outbox/Cargo.toml` (moving `async-trait` from dev-deps, as CR-003 did for other
crates). All three are already in `[workspace.dependencies]`, so the root `Cargo.toml` is unchanged;
`Cargo.lock` gains only the two new edges of `toolaah-outbox` (`serde_json`, `toolaah-clock`).
Merger: confirm or fold into the next CR.
