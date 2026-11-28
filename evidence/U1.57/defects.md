# U1.57 defects: send-back to merger

Date: 2026-11-27. Branch `factory/069-u1-57-m24-toolaah`, base `origin/main` =
`03e04de` (merge of PR #229, W0 wave-close record).

## D1: `toolaah-wa-flow` cannot depend on `toolaah-ports` or `toolaah-clock`

- **Prerequisite (spec Requirement 2).** `crates/toolaah-wa-flow` must be able
  to depend on `toolaah-ports` (feature `mock` for tests) and `toolaah-clock`.
  The `WaFlow` port, the `Idem`/`Db`/`Tx`/`Outbox`/`Notify`/`WaParse` ports,
  the DTOs, `Error`/`ErrorCode` and `Clock`/`FakeClock` all live there.
- **Found on `03e04de`:**
  - `crates/toolaah-wa-flow/Cargo.toml` `[dependencies]` lists only `tokio`;
    `[dev-dependencies]` lists only `async-trait` and `mockall`.
  - Root `Cargo.toml` still has `exclude = ["ops/model-check", "contracts"]`
    with the comment "contracts/{ports,types,clock} build on their own until
    U0.0 moves them into `members`".
  - `git grep 'toolaah-ports\|toolaah-clock' -- '*Cargo.toml'` matches only
    `contracts/clock/Cargo.toml`, `contracts/ports/Cargo.toml`; no workspace
    crate depends on them. `Cargo.lock` has no entry for either.
  - `waves/W0/close.md` records W0 as OPEN and the U0.0 integrator PR as not
    merged.
- **Why the unit stops.** Adding the dependency means editing
  `crates/toolaah-wa-flow/Cargo.toml`, `Cargo.lock` and the root `Cargo.toml`,
  all outside U1.57 `owned_paths` and governed by `04-lld/02-shared-files.md`
  §1 ("No `[dependencies]` change without CR"). Spec Out of scope: "If a
  dependency is missing, send the job back instead."
- **Needed from the merger / M00 (U0.0 or a CR):**
  1. Make `contracts/ports`, `contracts/types`, `contracts/clock` buildable
     from the workspace (move into `members` or keep as path deps).
  2. In `crates/toolaah-wa-flow/Cargo.toml`:
     - `[dependencies]`: `toolaah-ports = { path = "../../contracts/ports" }`,
       `toolaah-clock = { path = "../../contracts/clock" }`
       (and `async-trait` as a normal dependency if the `WaFlow` impl should
       use the macro; otherwise U1.57 hand-writes the boxed future).
     - `[dev-dependencies]`: `toolaah-ports` with `features = ["mock"]`.
  3. Update `Cargo.lock`.
- **owner:** merger (U0.0 integrator) / M00 CR.
- **Resume:** once that lands on `origin/main`, re-run U1.57 build round 1.

### D1 resolution (2026-11-28, build round 2)

- Closed by CR-002 (PR #246, on `origin/main` `052152f`, merged into the
  branch as `e90c92f`): `contracts/{ports,types,clock}` are workspace members
  and `toolaah-wa-flow` depends on `toolaah-ports` (dev: `features = ["mock"]`)
  and `toolaah-types`.
- Remaining differences, worked around inside owned paths (no manifest edit):
  - `toolaah-clock` is not a direct dependency. `Clock` and `Mono` come through
    the `toolaah-ports` re-export; the tests use a small hand-written test clock
    instead of `toolaah_clock::FakeClock`.
  - `async-trait` is still dev-only, so the `WaFlow` impl is the hand-written
    boxed future the macro expands to (spec Requirement 2).
