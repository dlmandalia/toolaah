# U1.78 defects

## D1: toolaah-ai-adapter cannot use toolaah-ports or toolaah-clock (RESOLVED)

Found 2026-11-27 by the U1.78 builder on `origin/main` = `03e04de`: the root
`Cargo.toml` excluded `contracts`, and `toolaah-ai-adapter/Cargo.toml` had no
contract dependency.

Resolved 2026-11-28 by CR-002 (PR #246), merged into this branch from
`origin/main`:
- `contracts/ports`, `contracts/types` and `contracts/clock` are workspace members.
- `toolaah-ai-adapter/Cargo.toml` has `toolaah-ports` and `toolaah-types`.
- `toolaah-clock` is not a direct dependency; `toolaah_ports` re-exports
  `Clock`, `Mono`, `UtcTime` and `IstDate`, which is all `src/local/` needs.
  The tests use a test-local `FakeClock` with the same semantics, as
  `crates/toolaah-stock/tests/dup_bar` does for the same reason.

No `Cargo.toml` was edited by U1.78.
