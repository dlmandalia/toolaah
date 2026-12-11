# U2.33 defects (for the merger)

Checked 2026-12-04 against `origin/main` `6b1cd7f`.

## D1: `DueState` is a local mirror of U2.30 `due_state` (open, not blocking)

`crates/toolaah-do/src/future_pack/mod.rs` defines `pub enum DueState { Due, Future, Hold }`
and takes it from the caller. It mirrors U2.30's `due_state` (DUE | FUTURE | HOLD) in
`crates/toolaah-trade/src/cut_qty/`, which `toolaah-do` cannot import: it has no
`toolaah-trade` dependency and its `Cargo.toml` is not owned by U2.33. The module never
re-derives the state from `promised_date` or a clock. Once the `Trade` DTO carries
`due_state` (U2.37 / M00), or once these crates can reach M09's type, `future_pack` should
take that type instead of the local enum. Owner: merger or M00.

## D2: no dedicated pack-list `AskKind` (open, not blocking)

`AskKind` in `contracts/ports/src/dto.rs` has no pack-list kind, so `pack_list_gate` opens
the ask with `AskKind::File` (the packing list is a file a member sends, FR-63). A dedicated
kind needs a `contracts/ports` change plus `sql/0005` `ask.kind`. Owner: M00.

## D3: nothing calls `future_pack` or `pack_list_gate` yet (open, not blocking)

Both modules are library functions with no caller. Wiring `future_pack` into
`DoService::pack` (U1.35 `issue/` stub) and routing the M24 -> M20 answer for the
pack-list ask are owned by other units. Owner: those units / the wave integrator.
