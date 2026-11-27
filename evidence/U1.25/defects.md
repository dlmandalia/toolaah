# U1.25 defects (missing prerequisites)

First checked 2026-11-27 against `origin/main` `03e04de`; re-checked 2026-11-28
against `origin/main` `65e7098` (CR-002, PR #246).

## D1: `toolaah-alloc` had no `toolaah-ports` dependency (resolved)

At `03e04de` the crate listed only `tokio`, and `contracts/` was excluded from
the workspace, so the unit could not start (spec requirement 1).

Resolved by CR-002 (PR #246, on `main` at `65e7098`): `contracts/{ports,types,clock}`
are workspace members, and `crates/toolaah-alloc/Cargo.toml` has `toolaah-ports`
and `toolaah-types` in `[dependencies]` and `toolaah-ports` with `features = ["mock"]`
in `[dev-dependencies]`. The unit was built on top of it with no manifest change.

## D2: `tools/cov-hot` is not on `main` (open, not blocking)

`tools/` has no `cov-hot`. Spec requirement 12 falls back to a locally installed
`cargo llvm-cov` (0.9.2); see `coverage.log`. Owner: Lakshmana (`tools/`).

## D3: `FakeClock` is not reachable from crate tests (open, not blocking)

`toolaah-ports` re-exports `Clock`, `IstDate`, `Mono` and `UtcTime` from
`toolaah-clock`, but not `FakeClock`, and `toolaah-alloc` does not depend on
`toolaah-clock` directly. The Path B tests use a small fixed `TestClock` in
`tests/path_b/fakes.rs` instead (spec requirement 11 allows hand fakes). Fix
(owner: M00): re-export `FakeClock` from `toolaah-ports` behind `mock`, or add
`toolaah-clock` as a dev-dependency of the W1 crates.

## D4: `cargo::unused_dependencies` warning for `tokio` (open, not blocking)

`cargo` warns that `tokio` in `[dependencies]` of `crates/toolaah-alloc/Cargo.toml`
is unused (Path B uses it only in tests through `#[tokio::test]`). It is a
manifest warning, not a clippy lint, so `cargo clippy -- -D warnings` still exits
0. Owner: M00 (manifest), if the warning should go.
