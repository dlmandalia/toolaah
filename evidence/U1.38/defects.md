# U1.38 defects (for the merger)

Date: 2026-11-27. Base: origin/main 03e04de (after U0.0 #2 closed and W0 wave close #229).

## D1: `toolaah-vault` cannot see `toolaah-ports`

U1.38 implements the frozen M17 port `toolaah_ports::TemplateStore` and tests it
against `MockTemplateStore` (feature `mock`). On origin/main 03e04de, the build
cannot reach either:

- `crates/toolaah-vault/Cargo.toml` has only dev-deps `async-trait` and `mockall`.
  It has no `toolaah-ports` dependency and no `toolaah-ports` dev-dependency with
  feature `mock`.
- Root `Cargo.toml` line 41: `exclude = ["ops/model-check", "contracts"]`. The
  comment above it says contracts build on their own "until U0.0 moves them into
  `members`". U0.0 (issue #2) is closed, and the move has not happened.
- No crate under `crates/` references `toolaah_ports`.

Both Cargo.toml files are outside U1.38's owned paths and are frozen shared files
(04-lld/02-shared-files.md §1). Per spec Requirement 12, U1.38 does not edit them
and does not work around the gap (no path includes, no copy of the port).

### Fix needed (merger / M00)

1. Make `contracts/ports` (and its deps `contracts/types`, `contracts/clock` as
   needed) reachable from the workspace: move them into `members` or add path
   dependencies, and update `Cargo.lock`.
2. In `crates/toolaah-vault/Cargo.toml`:
   - `[dependencies] toolaah-ports = { path = "../../contracts/ports" }`
     (or the workspace equivalent).
   - `[dev-dependencies] toolaah-ports = { path = "../../contracts/ports", features = ["mock"] }`.

Once this is on main, U1.38 can be rebuilt as specified with no further changes
to shared files.
