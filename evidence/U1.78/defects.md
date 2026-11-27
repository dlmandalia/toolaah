# U1.78 defects

## D1: toolaah-ai-adapter cannot use toolaah-ports or toolaah-clock (blocks U1.78)

Found 2026-11-27 by the U1.78 builder, on `origin/main` = `03e04de` (after
U0.0 / PR #229 merged). Spec requirement 12 applies: no `Cargo.toml` was edited.

Evidence:
- `toolaah-ai-adapter/Cargo.toml` `[dependencies]` lists only `axum`, `hyper`,
  `serde`, `serde_json`, `sha2` and `tokio`. There is no `toolaah-ports` or
  `toolaah-clock`.
- The root `Cargo.toml` has `exclude = ["ops/model-check", "contracts"]`, so
  `contracts/ports`, `contracts/types` and `contracts/clock` are not workspace
  members and are not in `Cargo.lock`.
- `git grep "toolaah-ports\|toolaah-clock" origin/main -- '*Cargo.toml'` finds
  them only in `contracts/*/Cargo.toml`.

U1.78 needs `toolaah_clock::{Clock, Mono, FakeClock}` for the deadline and
`toolaah_ports::AttemptOutcome` for the outcome mapping, so the module and its
tests cannot compile without these lines.

Missing lines (owner: merger / M00 CR, `04-lld/02-shared-files.md` section 1):
1. Root `Cargo.toml`: add `contracts/ports`, `contracts/types` and
   `contracts/clock` to `members` (drop `contracts` from `exclude`), and
   refresh `Cargo.lock`.
2. `toolaah-ai-adapter/Cargo.toml` `[dependencies]`:
   ```toml
   toolaah-ports = { path = "../contracts/ports" }
   toolaah-clock = { path = "../contracts/clock" }
   ```
   (or the workspace-dependency form U0.0 chooses).

No other crate is needed: the transport is built on the existing `hyper`
(client, http1) and `tokio`.

Once these land, re-queue U1.78; the spec needs no change.
