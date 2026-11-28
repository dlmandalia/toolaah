# U1.68 defects

## D1: precondition missing, job sent back to the merger (U0.0) — resolved

Checked on origin/main `03e04de` (2026-11-27):

- `crates/toolaah-sheet/Cargo.toml` had no `[dependencies]` at all; only the
  dev-dependencies `async-trait` and `mockall`. `toolaah-ports` and
  `toolaah-types` were missing.
- Root `Cargo.toml` still had `exclude = ["ops/model-check", "contracts"]`.

Resolved by CR-002 (PR #246). Re-checked on origin/main `052152f`
(2026-11-28): `crates/toolaah-sheet/Cargo.toml` has `toolaah-ports` and
`toolaah-types` under `[dependencies]`, and `contracts/{ports,types,clock}`
are workspace `members`. U1.68 was built on that base with no manifest edit.

Still open: `toolaah-ports` is not a dev-dependency with the `mock` feature,
so `MockSheet` is not available to `cargo test -p toolaah-sheet`. The port
test compares `TestSheet` against a hand-written fixed-result `Sheet` instead,
as the spec allows.

## D2: FR-87 old-excess notes cannot be persisted

`contracts/sql/0003_trade_stock_alloc.sql` `excess_entry` has
`alloc_id bigint not null` and no text column, and no port method takes an
old-sheet note. So an `OldExcessNote` (FR-87: "store it as a note only (no
money), cleared by hand") has no table or port to land in. Ask M00, through a
CR: which table and port hold old-sheet notes and their cleared state. Until
then U1.68 hands notes only to its own `ImportStore::write_notes` seam.
