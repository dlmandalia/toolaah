# U1.68 defects

## D1: precondition missing, job sent back to the merger (U0.0)

Checked on origin/main `03e04de` (2026-11-27):

- `crates/toolaah-sheet/Cargo.toml` has no `[dependencies]` at all; only the
  dev-dependencies `async-trait` and `mockall`. `toolaah-ports` and
  `toolaah-types` are missing.
- Root `Cargo.toml` still has `exclude = ["ops/model-check", "contracts"]`,
  with the comment "contracts/{ports,types,clock} build on their own until
  U0.0 moves them into `members`".
- No crate under `crates/` depends on `toolaah-ports` or `toolaah-types` yet.

U1.68 needs `toolaah_ports::{Error, ErrorCode, FieldErr, WriteCtx, IstDate,
Sheet}` and `toolaah_types::{Qty, Money}`. These files are outside U1.68's
`owned_paths`, and per `04-lld/02-shared-files.md` §1 dependencies change
only through a CR or the merger. No code was written.

Ask to the merger: add to `crates/toolaah-sheet/Cargo.toml`

```toml
[dependencies]
toolaah-ports = { path = "../../contracts/ports" }
toolaah-types = { path = "../../contracts/types" }
```

(plus `toolaah-ports` with the `mock` feature under `[dev-dependencies]`, if
`MockSheet` is to be used in tests), and move `contracts/*` from `exclude`
into `members` (or otherwise make them buildable from the workspace), then
re-queue U1.68.

## D2: FR-87 old-excess notes cannot be persisted

`contracts/sql/0003_trade_stock_alloc.sql` `excess_entry` has
`alloc_id bigint not null` and no text column, and no port method takes an
old-sheet note. So an `OldExcessNote` (FR-87: "store it as a note only (no
money), cleared by hand") has no table or port to land in. Ask M00, through a
CR: which table and port hold old-sheet notes and their cleared state. Until
then U1.68 hands notes only to its own `ImportStore::write_notes` seam.
