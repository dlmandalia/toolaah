# U1.4 defects: prerequisites missing on main for M03 toolaah-idem

Found while building U1.4 on `origin/main` after CR-002 (PR #246). None is
fixed here: each needs a path outside this issue's `owned_paths`
(`crates/toolaah-idem/src/idem/**`, `crates/toolaah-idem/tests/idem/**`,
`evidence/U1.4/**`). For the merger to route.

## D1. `toolaah-clock` is not a dependency, so tests cannot name `FakeClock`
- `crates/toolaah-idem/Cargo.toml` has `toolaah-ports` and `toolaah-types`
  but not `toolaah-clock`. `toolaah-ports` re-exports `Clock`, `Mono`,
  `IstDate` and `UtcTime`, but not `FakeClock`.
- The tests use `StepClock` (`tests/idem/support.rs`), a 20-line `Clock`
  implementation moved only by `advance`, with the same monotonic behaviour as
  `FakeClock::advance`.
- Fix: add `toolaah-clock = { workspace = true }` to `[dev-dependencies]` of
  `crates/toolaah-idem/Cargo.toml` (CR, root manifests are W0-locked); then
  `support::fixture` can build on `FakeClock` and `StepClock` goes.

## D2. `async-trait` is a dev-dependency only
- The `Idem` port is declared with `#[async_trait]`. `toolaah-idem` cannot use
  the macro in library code, so `src/idem/service.rs` writes the `Idem`
  methods out in the form the macro expands to (boxed `Send` futures with the
  same lifetimes). Behaviour is the same; the code is wordier.
- Fix: move `async-trait` to `[dependencies]` in
  `crates/toolaah-idem/Cargo.toml`; the impl can then use `#[async_trait]`.
- Related: `cargo clippy` warns that the normal dependency `tokio` is unused
  in the library (`cargo::unused_dependencies`); it is used only by tests.

## D3. `compose.test.yml` is not in the repo
- The issue's commands start with
  `docker compose -f compose.test.yml --profile db up -d --wait`. The file
  does not exist on main. This unit needs no database (in-memory store, see
  D5), so the nextest and clippy commands were run without it.

## D4. `tools/cov-hot` is not in the repo
- `idem_hot_path_100pct_lines` names `tools/cov-hot`. It does not exist, so
  line coverage of `src/idem/**` was measured with `cargo llvm-cov`
  (`coverage.txt`).

## D5. No Postgres binding of the claim store
- The crate has no `sqlx` dependency and the `Tx` port only exposes
  `commit()`, so the claim rules sit behind the crate-local `ClaimStore` trait
  with the in-memory `MemStore` (same CAS rules as 04-lld/00-claim-state §3).
- `ClaimStore` is synchronous. A Postgres binding (with the 250 ms acquire
  limit, `lock_timeout = 1 s` for the sweeper, and `finish` running inside the
  caller's `Tx`) is later wiring and may make the seam async and give `Tx`
  a way to run statements.
